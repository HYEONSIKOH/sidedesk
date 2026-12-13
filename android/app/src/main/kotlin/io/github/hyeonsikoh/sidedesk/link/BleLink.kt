package io.github.hyeonsikoh.sidedesk.link

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothGattServer
import android.bluetooth.BluetoothGattServerCallback
import android.bluetooth.BluetoothGattService
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothServerSocket
import android.bluetooth.BluetoothSocket
import android.bluetooth.le.AdvertiseCallback
import android.bluetooth.le.AdvertiseData
import android.bluetooth.le.AdvertiseSettings
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.ParcelUuid
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import uniffi.sidedesk_core.bleDataInUuid
import uniffi.sidedesk_core.bleDataOutUuid
import uniffi.sidedesk_core.bleModelData
import uniffi.sidedesk_core.bleModelUuid
import uniffi.sidedesk_core.bleServiceData
import uniffi.sidedesk_core.bleServiceUuid
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * 블루투스 LE 로 자기를 알리고(알림 신호), 컴퓨터가 L2CAP 채널로 붙어 오면 받는다.
 * L2CAP 채널을 열 수 없는 컴퓨터(윈도우)는 GATT 특성 둘(쓰기, 알림)로 같은 바이트를 주고받는다.
 * 블루투스로는 등록하지 않고, 키를 확인하기 전에는 지금 연결과 화면을 건드리지 않는다.
 */
@SuppressLint("MissingPermission")
class BleLink(
    private val context: Context,
    private val owner: LinkOwner,
    private val keys: KeyFiles,
) {
    val problem = MutableStateFlow<String?>(null)

    private val service = UUID.fromString(bleServiceUuid())
    private var running = false
    private var server: BluetoothServerSocket? = null
    private var gatt: BluetoothGattServer? = null
    private var advertising: AdvertiseCallback? = null
    /** 알림 신호를 다시 낸다. 연결이 잡히면 기기가 신호를 멈추는데, 그러면 다른(또는 다시 켠) 컴퓨터가 폰을 못 찾는다. */
    @Volatile private var readvertise: (() -> Unit)? = null
    private var watching: BroadcastReceiver? = null

    /** Ready 전 접속은 하나만 받는다. */
    private val checking = AtomicBoolean(false)

    /** GATT 통로로 붙은 컴퓨터마다 하나. 기기 주소로 찾는다. */
    private val gattPipes = ConcurrentHashMap<String, GattPipe>()

    /** 기기마다 합의한 ATT MTU. 모르면 기본 23 */
    private val mtus = ConcurrentHashMap<String, Int>()

    @Synchronized
    fun start() {
        if (running) return
        running = true
        watchPower()
        open()
    }

    /** 알림 신호와 서버가 열려 있는지 */
    @Synchronized
    fun isOpen(): Boolean = running && server != null

    @Synchronized
    fun stop() {
        running = false
        watching?.let { runCatching { context.unregisterReceiver(it) } }
        watching = null
        close()
    }

    private fun adapter(): BluetoothAdapter? = context.getSystemService(BluetoothManager::class.java)?.adapter

    private fun allowed(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        return listOf(Manifest.permission.BLUETOOTH_ADVERTISE, Manifest.permission.BLUETOOTH_CONNECT).all {
            context.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED
        }
    }

    @Synchronized
    private fun open() {
        if (!running || server != null) return
        val adapter = adapter() ?: return say("이 기기는 블루투스가 없어 USB 로만 연결합니다")
        if (!allowed()) return say("블루투스 권한이 없어 USB 로만 연결합니다")
        if (!adapter.isEnabled) return say("블루투스가 꺼져 있어 USB 로만 연결합니다")
        val advertiser = adapter.bluetoothLeAdvertiser
            ?: return say("이 기기는 블루투스 알림 신호를 낼 수 없어 USB 로만 연결합니다")
        val opened = try {
            adapter.listenUsingInsecureL2capChannel()
        } catch (error: Exception) {
            Log.w(TAG, "L2CAP 를 열지 못함", error)
            return say("블루투스 연결을 열지 못해 USB 로만 연결합니다")
        }
        server = opened
        // 사전 확인에서 GATT 서버가 없을 때 맥 붙기가 끝나지 않은 적이 있어 서비스 하나를 둔다(원인은 확실하지 않음).
        // 그 서비스에 기종 이름 특성을 두어, 컴퓨터가 등록 전에도 잠깐 붙어 이름을 읽게 한다.
        val modelUuid = UUID.fromString(bleModelUuid())
        val modelValue = bleModelData(android.os.Build.MODEL.orEmpty())
        val inUuid = UUID.fromString(bleDataInUuid())
        val outUuid = UUID.fromString(bleDataOutUuid())
        val outCharacteristic = BluetoothGattCharacteristic(
            outUuid,
            BluetoothGattCharacteristic.PROPERTY_NOTIFY,
            0,
        ).apply {
            addDescriptor(
                BluetoothGattDescriptor(
                    CCCD,
                    BluetoothGattDescriptor.PERMISSION_READ or BluetoothGattDescriptor.PERMISSION_WRITE,
                ),
            )
        }
        var server: BluetoothGattServer? = null
        server = context.getSystemService(BluetoothManager::class.java)
            .openGattServer(context, object : BluetoothGattServerCallback() {
                override fun onConnectionStateChange(device: BluetoothDevice, status: Int, newState: Int) {
                    Log.i(TAG, "블루투스 연결 상태 $newState")
                    // 붙을 때 기기가 신호를 멈추고, 연결 중에 새로 낸 신호는 끊긴 뒤 컴퓨터에 안 보이는 일이 있다.
                    // 붙을 때와 떨어질 때 모두 신호를 새로 낸다.
                    if (newState == BluetoothGatt.STATE_CONNECTED || newState == BluetoothGatt.STATE_DISCONNECTED) {
                        readvertise?.invoke()
                    }
                    if (newState == BluetoothGatt.STATE_DISCONNECTED) {
                        mtus.remove(device.address)
                        gattPipes.remove(device.address)?.end()
                    }
                }

                override fun onMtuChanged(device: BluetoothDevice, mtu: Int) {
                    mtus[device.address] = mtu
                }

                override fun onCharacteristicWriteRequest(
                    device: BluetoothDevice,
                    requestId: Int,
                    characteristic: BluetoothGattCharacteristic,
                    preparedWrite: Boolean,
                    responseNeeded: Boolean,
                    offset: Int,
                    value: ByteArray?,
                ) {
                    val pipe = gattPipes[device.address]
                    val ok = characteristic.uuid == inUuid && !preparedWrite && offset == 0 && pipe != null
                    if (!ok) Log.i(TAG, "받지 않은 쓰기 이어쓰기=$preparedWrite 위치=$offset 통로=${pipe != null} 크기=${value?.size}")
                    if (ok && value != null && value.isNotEmpty()) pipe!!.received(value)
                    if (responseNeeded) {
                        val status = if (ok) BluetoothGatt.GATT_SUCCESS else BluetoothGatt.GATT_WRITE_NOT_PERMITTED
                        runCatching { server?.sendResponse(device, requestId, status, 0, null) }
                    }
                }

                override fun onDescriptorWriteRequest(
                    device: BluetoothDevice,
                    requestId: Int,
                    descriptor: BluetoothGattDescriptor,
                    preparedWrite: Boolean,
                    responseNeeded: Boolean,
                    offset: Int,
                    value: ByteArray?,
                ) {
                    val ours = descriptor.uuid == CCCD && descriptor.characteristic?.uuid == outUuid
                    // 받을지 먼저 정하고 그 결과로 답한다. 못 받으면 실패로 답해 컴퓨터가 나중에 다시 붙게 한다.
                    val status = when {
                        !ours -> BluetoothGatt.GATT_WRITE_NOT_PERMITTED
                        value != null && value.isNotEmpty() && (value[0].toInt() and 0x01) != 0 ->
                            if (server?.let { startGatt(it, device, outCharacteristic) } == true) {
                                BluetoothGatt.GATT_SUCCESS
                            } else {
                                BluetoothGatt.GATT_FAILURE
                            }
                        else -> {
                            gattPipes.remove(device.address)?.end()
                            BluetoothGatt.GATT_SUCCESS
                        }
                    }
                    if (responseNeeded) runCatching { server?.sendResponse(device, requestId, status, 0, null) }
                }

                override fun onNotificationSent(device: BluetoothDevice, status: Int) {
                    gattPipes[device.address]?.sent(status == BluetoothGatt.GATT_SUCCESS)
                }

                override fun onCharacteristicReadRequest(
                    device: BluetoothDevice,
                    requestId: Int,
                    offset: Int,
                    characteristic: BluetoothGattCharacteristic,
                ) {
                    val ok = characteristic.uuid == modelUuid && offset <= modelValue.size
                    val value = if (ok) modelValue.copyOfRange(offset, modelValue.size) else null
                    val status = if (ok) BluetoothGatt.GATT_SUCCESS else BluetoothGatt.GATT_READ_NOT_PERMITTED
                    runCatching { server?.sendResponse(device, requestId, status, offset, value) }
                }
            })
        gatt = server?.also {
            val ours = BluetoothGattService(service, BluetoothGattService.SERVICE_TYPE_PRIMARY)
            ours.addCharacteristic(
                BluetoothGattCharacteristic(
                    modelUuid,
                    BluetoothGattCharacteristic.PROPERTY_READ,
                    BluetoothGattCharacteristic.PERMISSION_READ,
                ),
            )
            ours.addCharacteristic(
                BluetoothGattCharacteristic(
                    inUuid,
                    BluetoothGattCharacteristic.PROPERTY_WRITE or BluetoothGattCharacteristic.PROPERTY_WRITE_NO_RESPONSE,
                    BluetoothGattCharacteristic.PERMISSION_WRITE,
                ),
            )
            ours.addCharacteristic(outCharacteristic)
            it.addService(ours)
        }
        val data = AdvertiseData.Builder()
            .setIncludeDeviceName(false)
            .addServiceData(ParcelUuid(service), bleServiceData(opened.psm.toUShort(), keys.identity().publicKey))
            .build()
        advertise(advertiser, data, withName = true)
        readvertise = {
            synchronized(this) {
                if (running && this.server != null) {
                    advertising?.let { old -> runCatching { advertiser.stopAdvertising(old) } }
                    advertise(advertiser, data, withName = true)
                }
            }
        }
        Thread({ accept(opened) }, "sidedesk-ble-accept").start()
    }

    /** 기기 이름이 길어 스캔 응답에 안 들어가면 이름 없이 다시 알린다. */
    private fun advertise(advertiser: android.bluetooth.le.BluetoothLeAdvertiser, data: AdvertiseData, withName: Boolean) {
        // 스캔 응답에는 기종 이름(예: SM-A716S)을 싣는다. 컴퓨터는 등록 전에도 이 이름으로 보인다.
        // 자리가 모자라 실패하면 응답 없이 다시 알린다.
        val response = if (withName) {
            AdvertiseData.Builder()
                .setIncludeDeviceName(false)
                .addServiceData(ParcelUuid(UUID.fromString(bleModelUuid())), bleModelData(android.os.Build.MODEL.orEmpty()))
                .build()
        } else {
            AdvertiseData.Builder().build()
        }
        val settings = AdvertiseSettings.Builder()
            .setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_BALANCED)
            .setConnectable(true)
            .build()
        val callback = object : AdvertiseCallback() {
            override fun onStartSuccess(settingsInEffect: AdvertiseSettings) {
                problem.value = null
            }

            override fun onStartFailure(errorCode: Int) {
                Log.w(TAG, "알림 신호 실패 $errorCode")
                if (withName && errorCode == ADVERTISE_FAILED_DATA_TOO_LARGE) {
                    synchronized(this@BleLink) {
                        // 닫았다 다시 연 뒤 늦게 온 옛 실패는 무시한다.
                        if (advertising === this && running && server != null) advertise(advertiser, data, false)
                    }
                    return
                }
                problem.value = "블루투스 알림 신호를 내지 못해 USB 로만 연결합니다"
            }
        }
        advertising = callback
        advertiser.startAdvertising(settings, data, response, callback)
    }

    /**
     * 컴퓨터가 알림을 켰다. L2CAP 접속과 같은 규칙(Ready 전에는 하나만)으로 연결을 시작한다.
     * 받았으면 true. 같은 기기의 앞 연결이 남아 있으면 그것을 끝내고 이번은 받지 않는다(컴퓨터가 다시 붙는다).
     */
    private fun startGatt(server: BluetoothGattServer, device: BluetoothDevice, out: BluetoothGattCharacteristic): Boolean {
        gattPipes.remove(device.address)?.let {
            it.end()
            return false
        }
        if (!checking.compareAndSet(false, true)) {
            Log.i(TAG, "확인 중인 블루투스 접속이 있어 GATT 접속을 받지 않음")
            return false
        }
        val pipe = GattPipe(server, device, out) { mtus[device.address] ?: DEFAULT_MTU }
        gattPipes[device.address] = pipe
        Thread({
            val held = AtomicBoolean(true)
            val letGo = { if (held.compareAndSet(true, false)) checking.set(false) }
            Connection(pipe, Via.Bluetooth, owner, keys, null, READY_LIMIT_NANOS, letGo).run()
            letGo()
            // 이 연결이 아직 목록에 있을 때만(끊김이나 새 연결이 먼저 치우지 않았을 때만) 컴퓨터와의 GATT 연결을 끊는다.
            if (gattPipes.remove(device.address, pipe)) runCatching { server.cancelConnection(device) }
        }, "sidedesk-ble-gatt").start()
        return true
    }

    @Synchronized
    private fun close() {
        readvertise = null
        gattPipes.values.forEach { it.end() }
        gattPipes.clear()
        mtus.clear()
        advertising?.let { callback -> runCatching { adapter()?.bluetoothLeAdvertiser?.stopAdvertising(callback) } }
        advertising = null
        runCatching { server?.close() }
        server = null
        runCatching { gatt?.close() }
        gatt = null
    }

    private fun say(text: String) {
        Log.i(TAG, text)
        problem.value = text
    }

    private fun accept(opened: BluetoothServerSocket) {
        while (true) {
            val socket = try {
                opened.accept()
            } catch (error: Exception) {
                return
            }
            if (!checking.compareAndSet(false, true)) {
                Log.i(TAG, "확인 중인 블루투스 접속이 있어 새 접속을 닫음")
                runCatching { socket.close() }
                continue
            }
            Thread({
                // 이 접속이 잡은 확인 자리는 이 접속이 한 번만 놓는다.
                val held = AtomicBoolean(true)
                val letGo = { if (held.compareAndSet(true, false)) checking.set(false) }
                val pipe = BlePipe(socket)
                Connection(pipe, Via.Bluetooth, owner, keys, null, READY_LIMIT_NANOS, letGo).run()
                letGo()
            }, "sidedesk-ble").start()
        }
    }

    /** 블루투스가 꺼졌다 켜지면 다시 연다. */
    private fun watchPower() {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                when (intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, BluetoothAdapter.ERROR)) {
                    BluetoothAdapter.STATE_ON -> open()
                    BluetoothAdapter.STATE_OFF -> {
                        close()
                        say("블루투스가 꺼져 있어 USB 로만 연결합니다")
                    }
                }
            }
        }
        watching = receiver
        context.registerReceiver(receiver, IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED))
    }

    /** L2CAP 소켓. 읽기는 막고 기다리는 스레드 하나가 받아 큐에 넣는다. */
    private class BlePipe(private val socket: BluetoothSocket) : Pipe {
        private val queue = LinkedBlockingQueue<ByteArray>()
        private val output = socket.outputStream

        init {
            Thread({
                val input = socket.inputStream
                val buffer = ByteArray(16 * 1024)
                try {
                    while (true) {
                        val count = input.read(buffer)
                        if (count < 0) break
                        queue.put(buffer.copyOf(count))
                    }
                } catch (error: Exception) {
                    // 닫히면 끝
                }
                queue.put(END)
            }, "sidedesk-ble-read").start()
        }

        override fun receive(): ByteArray? {
            val bytes = queue.poll(POLL_MILLIS, TimeUnit.MILLISECONDS) ?: return ByteArray(0)
            if (bytes === END) {
                queue.put(END)
                return null
            }
            return bytes
        }

        override fun send(bytes: ByteArray) = output.write(bytes)

        override fun close() {
            runCatching { socket.close() }
        }

        private companion object {
            val END = ByteArray(0)
        }
    }

    /**
     * GATT 통로. 컴퓨터가 쓴 값은 큐로 받고, 보낼 것은 MTU 에 맞게 잘라 알림으로 하나씩 보낸다.
     * 알림은 앞 것이 나간 뒤(onNotificationSent)에만 다음 것을 보낸다.
     */
    private class GattPipe(
        private val server: BluetoothGattServer,
        private val device: BluetoothDevice,
        private val out: BluetoothGattCharacteristic,
        private val mtu: () -> Int,
    ) : Pipe {
        private val queue = LinkedBlockingQueue<ByteArray>()
        private val room = Semaphore(1)
        private val ended = AtomicBoolean(false)
        @Volatile private var lastOk = true

        fun received(bytes: ByteArray) {
            if (!ended.get()) queue.put(bytes.copyOf())
        }

        fun sent(ok: Boolean) {
            lastOk = ok
            room.release()
        }

        fun end() {
            if (ended.compareAndSet(false, true)) {
                queue.put(END)
                room.release()
            }
        }

        override fun receive(): ByteArray? {
            val bytes = queue.poll(POLL_MILLIS, TimeUnit.MILLISECONDS) ?: return ByteArray(0)
            if (bytes === END) {
                queue.put(END)
                return null
            }
            return bytes
        }

        @Suppress("DEPRECATION")
        override fun send(bytes: ByteArray) {
            // 특성 값은 규격상 512바이트까지다. MTU 가 517 이어도 514 로 보내면 받는 쪽이 자른다.
            val step = (mtu() - 3).coerceIn(20, 512)
            var at = 0
            while (at < bytes.size) {
                if (!room.tryAcquire(SEND_LIMIT_MILLIS, TimeUnit.MILLISECONDS)) throw java.io.IOException("블루투스 알림이 나가지 않음")
                if (ended.get()) throw java.io.IOException("블루투스 연결이 끊김")
                if (!lastOk) throw java.io.IOException("블루투스 알림을 보내지 못함")
                val chunk = bytes.copyOfRange(at, minOf(bytes.size, at + step))
                val started = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    server.notifyCharacteristicChanged(device, out, false, chunk) == android.bluetooth.BluetoothStatusCodes.SUCCESS
                } else {
                    out.value = chunk
                    server.notifyCharacteristicChanged(device, out, false)
                }
                if (!started) {
                    room.release()
                    throw java.io.IOException("블루투스 알림을 보내지 못함")
                }
                at += chunk.size
            }
        }

        override fun close() {
            end()
        }

        private companion object {
            val END = ByteArray(0)
            const val SEND_LIMIT_MILLIS = 5_000L
        }
    }

    private companion object {
        const val TAG = "SideDeskBle"
        const val DEFAULT_MTU = 23

        /** 알림 켜기 서술자(Client Characteristic Configuration) */
        val CCCD: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
        const val POLL_MILLIS = 250L
        /** 연결을 받고 번호 화면이나 연결됨까지 기다리는 시간. 윈도우 GATT 는 처음에 20바이트씩 오가 2초로는 모자란다 */
        const val READY_LIMIT_NANOS = 10_000_000_000L
    }
}
