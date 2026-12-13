//! 윈도우 블루투스 LE 링크. 윈도우에는 LE L2CAP 채널을 여는 공개 API 가 없어서,
//! 폰의 GATT 특성 둘(컴퓨터가 쓰는 것, 폰이 알리는 것)로 같은 바이트를 주고받는다.
//! 찾기는 알림 신호 감시(능동 스캔)로 하고, 서비스 데이터의 지문과 스캔 응답의 기종 이름을 읽는다.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sidedesk_core::{
    BEACON_LEN, BLE_DATA_IN, BLE_DATA_OUT, BLE_MODEL, BLE_SERVICE, parse_model_data,
    parse_service_data,
};
use sidedesk_domain::{Conn, Link, Phone, PhoneLinks, PortError, Received};
use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
    BluetoothLEScanningMode,
};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue,
    GattCommunicationStatus, GattDeviceService, GattSession, GattValueChangedEventArgs,
    GattWriteOption,
};
use windows::Devices::Bluetooth::{
    BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter, IBuffer};
use windows::core::GUID;

/// 이만큼 알림 신호가 안 보이면 목록에서 뺀다(붙어 있는 기기는 빼지 않는다).
const GONE: Duration = Duration::from_secs(5);
/// 붙기를 시작하려면 이 안에 알림 신호가 보였어야 한다.
const FRESH: Duration = Duration::from_secs(3);
const READ_WAIT: Duration = Duration::from_millis(250);
const PREFIX: &str = "ble:";
/// 128비트 UUID 서비스 데이터(AD 형식 0x21)
const SERVICE_DATA_128: u8 = 0x21;
/// ATT 머리(3바이트)를 뺀 한 번에 쓸 수 있는 가장 작은 크기
const MIN_CHUNK: usize = 20;
/// 응답 없이 쓰기를 이만큼 하면 한 번은 응답을 받아, 큰 자료를 보낼 때 보내는 줄이 넘쳐 빠지지 않게 한다.
const BARRIER: usize = 8;

fn guid(text: &str) -> GUID {
    GUID::from_u128(u128::from_str_radix(&text.replace('-', ""), 16).expect("UUID"))
}

fn broken(what: &str) -> PortError {
    PortError::new(format!("블루투스 {what}"))
}

/// 본 기기 하나
struct Seen {
    last: Instant,
    beacon: Option<[u8; BEACON_LEN]>,
    name: Option<String>,
}

#[derive(Default)]
struct State {
    seen: HashMap<u64, Seen>,
    connected: HashSet<u64>,
    problem: Option<String>,
}

#[derive(Default)]
struct Hub {
    state: Mutex<State>,
    changed: Condvar,
}

impl Hub {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn id_of(address: u64) -> String {
    format!("{PREFIX}{address:012X}")
}

fn address_of(id: &str) -> Option<u64> {
    u64::from_str_radix(id.strip_prefix(PREFIX)?, 16).ok()
}

fn bytes_of(buffer: &IBuffer) -> windows::core::Result<Vec<u8>> {
    let reader = DataReader::FromBuffer(buffer)?;
    let mut bytes = vec![0; reader.UnconsumedBufferLength()? as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn buffer_of(bytes: &[u8]) -> windows::core::Result<IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    writer.DetachBuffer()
}

/// 알림 신호 하나에서 (서비스 UUID, 데이터) 짝을 꺼낸다. UUID 는 작은 끝 16바이트다.
fn service_data(args: &BluetoothLEAdvertisementReceivedEventArgs) -> Vec<(u128, Vec<u8>)> {
    let Ok(sections) = args
        .Advertisement()
        .and_then(|ad| ad.GetSectionsByType(SERVICE_DATA_128))
    else {
        return Vec::new();
    };
    sections
        .into_iter()
        .filter_map(|section| bytes_of(&section.Data().ok()?).ok())
        .filter(|bytes| bytes.len() >= 16)
        .map(|bytes| {
            let mut uuid = [0; 16];
            uuid.copy_from_slice(&bytes[..16]);
            (u128::from_le_bytes(uuid), bytes[16..].to_vec())
        })
        .collect()
}

/// 윈도우 블루투스 링크. 만들면 곧바로 찾기 시작한다.
pub struct WindowsBleLinks {
    hub: Arc<Hub>,
    _watcher: Option<BluetoothLEAdvertisementWatcher>,
}

impl WindowsBleLinks {
    pub fn start() -> Self {
        let hub = Arc::new(Hub::default());
        let watcher = Self::watch_air(&hub);
        if let Err(error) = &watcher {
            hub.lock().problem = Some(format!(
                "블루투스로 기기를 찾지 못합니다({})",
                error.message()
            ));
        }
        Self {
            hub,
            _watcher: watcher.ok(),
        }
    }

    fn watch_air(hub: &Arc<Hub>) -> windows::core::Result<BluetoothLEAdvertisementWatcher> {
        let watcher = BluetoothLEAdvertisementWatcher::new()?;
        // 스캔 응답(기종 이름)까지 받으려면 능동 스캔이어야 한다.
        watcher.SetScanningMode(BluetoothLEScanningMode::Active)?;
        let service = guid(BLE_SERVICE).to_u128();
        let model = guid(BLE_MODEL).to_u128();
        let hub = Arc::clone(hub);
        watcher.Received(&TypedEventHandler::new(
            move |_, args: windows::core::Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
                let Some(args) = args.as_ref() else {
                    return Ok(());
                };
                let pairs = service_data(args);
                let beacon = pairs
                    .iter()
                    .find(|(uuid, _)| *uuid == service)
                    .and_then(|(_, data)| parse_service_data(data))
                    .map(|(_, beacon)| beacon);
                let name = pairs
                    .iter()
                    .find(|(uuid, _)| *uuid == model)
                    .and_then(|(_, data)| parse_model_data(data));
                // 알림 신호와 스캔 응답은 따로 온다. 둘 중 SideDesk 표시가 없으면 이미 본 기기만 갱신한다.
                let address = args.BluetoothAddress()?;
                let mut state = hub.lock();
                if beacon.is_none() && name.is_none() && !state.seen.contains_key(&address) {
                    return Ok(());
                }
                let fresh = !state.seen.contains_key(&address);
                let seen = state.seen.entry(address).or_insert(Seen {
                    last: Instant::now(),
                    beacon: None,
                    name: None,
                });
                let before = (seen.beacon, seen.name.clone());
                seen.last = Instant::now();
                if beacon.is_some() {
                    seen.beacon = beacon;
                }
                if name.is_some() {
                    seen.name = name;
                }
                if fresh || before != (seen.beacon, seen.name.clone()) {
                    hub.changed.notify_all();
                }
                Ok(())
            },
        ))?;
        watcher.Start()?;
        Ok(watcher)
    }

    /// 오래 안 보인 기기는 지우고, 최근에 보였거나 붙어 있는 기기만 목록으로 낸다.
    fn list(state: &mut State) -> Result<Vec<Phone>, PortError> {
        if let Some(problem) = &state.problem {
            return Err(PortError::new(problem.clone()));
        }
        let connected = &state.connected;
        state
            .seen
            .retain(|address, seen| seen.last.elapsed() < GONE * 6 || connected.contains(address));
        let mut phones: Vec<Phone> = state
            .seen
            .iter()
            .filter(|(address, seen)| seen.last.elapsed() < GONE || connected.contains(*address))
            .filter_map(|(address, seen)| {
                Some(Phone {
                    id: id_of(*address),
                    model: seen.name.clone(),
                    blocked: None,
                    link: Link::Ble,
                    beacon: Some(seen.beacon?),
                })
            })
            .collect();
        phones.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(phones)
    }

    fn open(&self, address: u64) -> Result<WindowsBleConn, PortError> {
        let device = BluetoothLEDevice::FromBluetoothAddressAsync(address)
            .and_then(|op| op.join())
            .map_err(|_| broken("기기를 열지 못했습니다"))?;
        // 여기서부터는 실패해도 parts 가 놓일 때 연 것을 모두 닫는다.
        let mut parts = Opened {
            device,
            session: None,
            service: None,
        };
        // 연결을 붙잡아 두는 세션. 없으면 윈도우가 쓸 일이 없다고 보고 끊을 수 있다.
        let id = parts
            .device
            .BluetoothDeviceId()
            .map_err(|_| broken("기기를 열지 못했습니다"))?;
        let session = GattSession::FromDeviceIdAsync(&id)
            .and_then(|op| op.join())
            .map_err(|_| broken("연결을 열지 못했습니다"))?;
        let _ = session.SetMaintainConnection(true);
        parts.session = Some(session);
        let services = parts
            .device
            .GetGattServicesForUuidWithCacheModeAsync(
                guid(BLE_SERVICE),
                BluetoothCacheMode::Uncached,
            )
            .and_then(|op| op.join())
            .map_err(|_| broken("서비스를 찾지 못했습니다"))?;
        if services.Status().ok() != Some(GattCommunicationStatus::Success) {
            return Err(broken("서비스를 찾지 못했습니다"));
        }
        let service = services
            .Services()
            .ok()
            .and_then(|list| list.into_iter().next())
            .ok_or_else(|| broken("서비스를 찾지 못했습니다(폰 앱을 새 판으로 올리세요)"))?;
        let service = parts.service.insert(service);
        let characteristic = |uuid: &str| -> Result<GattCharacteristic, PortError> {
            let found = service
                .GetCharacteristicsForUuidWithCacheModeAsync(
                    guid(uuid),
                    BluetoothCacheMode::Uncached,
                )
                .and_then(|op| op.join())
                .map_err(|_| broken("통로를 찾지 못했습니다"))?;
            if found.Status().ok() != Some(GattCommunicationStatus::Success) {
                return Err(broken("통로를 찾지 못했습니다"));
            }
            found
                .Characteristics()
                .ok()
                .and_then(|list| list.into_iter().next())
                .ok_or_else(|| broken("통로를 찾지 못했습니다(폰 앱을 새 판으로 올리세요)"))
        };
        let input = characteristic(BLE_DATA_IN)?;
        let output = characteristic(BLE_DATA_OUT)?;
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let token = output
            .ValueChanged(&TypedEventHandler::new(
                move |_, args: windows::core::Ref<GattValueChangedEventArgs>| {
                    if let Some(args) = args.as_ref() {
                        let bytes = bytes_of(&args.CharacteristicValue()?)?;
                        let _ = tx.send(bytes);
                    }
                    Ok(())
                },
            ))
            .map_err(|_| broken("통로를 열지 못했습니다"))?;
        // 폰은 알림이 켜지는 순간을 이 컴퓨터와의 연결 시작으로 본다. 폰이 받지 못하면 실패로 답한다.
        let status = output
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::Notify,
            )
            .and_then(|op| op.join());
        if status.ok() != Some(GattCommunicationStatus::Success) {
            let _ = output.RemoveValueChanged(token);
            return Err(broken(
                "통로를 열지 못했습니다(폰이 다른 연결을 확인하는 중일 수 있습니다)",
            ));
        }
        Ok(WindowsBleConn {
            hub: Arc::clone(&self.hub),
            address,
            parts,
            input,
            output,
            token,
            incoming: rx,
            leftover: Vec::new(),
        })
    }
}

/// 붙으며 연 윈도우 객체. 놓일 때 연 순서의 반대로 닫는다(닫지 않으면 윈도우가 연결을 붙잡고 있을 수 있다).
struct Opened {
    device: BluetoothLEDevice,
    session: Option<GattSession>,
    service: Option<GattDeviceService>,
}

impl Drop for Opened {
    fn drop(&mut self) {
        if let Some(service) = self.service.take() {
            let _ = service.Close();
        }
        if let Some(session) = self.session.take() {
            let _ = session.Close();
        }
        let _ = self.device.Close();
    }
}

impl PhoneLinks for WindowsBleLinks {
    fn link(&self) -> Link {
        Link::Ble
    }

    fn attached(&self) -> Result<Vec<Phone>, PortError> {
        Self::list(&mut self.hub.lock())
    }

    fn watch(&self, changed: &mut dyn FnMut(Vec<Phone>)) -> Result<(), PortError> {
        let mut last: Option<Vec<Phone>> = None;
        loop {
            let mut state = self.hub.lock();
            let phones = Self::list(&mut state)?;
            if last.as_ref() != Some(&phones) {
                drop(state);
                changed(phones.clone());
                last = Some(phones);
                continue;
            }
            // 바뀐 것이 없어도 1초마다 다시 보아 사라진 기기를 뺀다.
            let _ = self
                .hub
                .changed
                .wait_timeout(state, Duration::from_secs(1))
                .unwrap_or_else(|lock| lock.into_inner());
        }
    }

    fn connect(&self, id: &str) -> Result<Box<dyn Conn>, PortError> {
        let address = address_of(id).ok_or_else(|| broken("기기 이름이 이상합니다"))?;
        {
            let mut state = self.hub.lock();
            let fresh = state
                .seen
                .get(&address)
                .is_some_and(|seen| seen.last.elapsed() < FRESH);
            if !fresh {
                return Err(broken("에서 기기가 보이지 않습니다"));
            }
            if !state.connected.insert(address) {
                return Err(broken("기기에 이미 붙어 있습니다"));
            }
        }
        self.hub.changed.notify_all();
        match self.open(address) {
            Ok(conn) => Ok(Box::new(conn)),
            Err(error) => {
                self.hub.lock().connected.remove(&address);
                self.hub.changed.notify_all();
                Err(error)
            }
        }
    }
}

struct WindowsBleConn {
    hub: Arc<Hub>,
    address: u64,
    parts: Opened,
    input: GattCharacteristic,
    output: GattCharacteristic,
    token: i64,
    incoming: Receiver<Vec<u8>>,
    /// 버퍼보다 큰 알림이 왔을 때 남은 바이트
    leftover: Vec<u8>,
}

impl WindowsBleConn {
    fn disconnected(&self) -> bool {
        self.parts.device.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Disconnected)
    }

    fn take(&mut self, buffer: &mut [u8]) -> usize {
        let count = self.leftover.len().min(buffer.len());
        buffer[..count].copy_from_slice(&self.leftover[..count]);
        self.leftover.drain(..count);
        count
    }
}

impl Conn for WindowsBleConn {
    fn receive(&mut self, buffer: &mut [u8]) -> Result<Received, PortError> {
        if !self.leftover.is_empty() {
            return Ok(Received::Bytes(self.take(buffer)));
        }
        match self.incoming.recv_timeout(READ_WAIT) {
            Ok(bytes) => {
                self.leftover = bytes;
                Ok(Received::Bytes(self.take(buffer)))
            }
            Err(RecvTimeoutError::Timeout) if !self.disconnected() => Ok(Received::Nothing),
            Err(_) => Ok(Received::Closed),
        }
    }

    /// 한 번에 보낼 수 있는 크기(합의한 PDU 에서 머리를 뺀 것)로 잘라 쓴다.
    /// 대부분은 응답 없이 쓰고, BARRIER 개마다와 마지막 조각은 응답을 받아 폰까지 갔는지 확인한다.
    fn send(&mut self, bytes: &[u8]) -> Result<(), PortError> {
        let pdu = self
            .parts
            .session
            .as_ref()
            .and_then(|session| session.MaxPduSize().ok())
            .unwrap_or(23) as usize;
        let step = pdu.saturating_sub(3).max(MIN_CHUNK);
        let count = bytes.len().div_ceil(step);
        for (index, chunk) in bytes.chunks(step).enumerate() {
            let confirm = (index + 1) % BARRIER == 0 || index + 1 == count;
            let option = if confirm {
                GattWriteOption::WriteWithResponse
            } else {
                GattWriteOption::WriteWithoutResponse
            };
            if self.disconnected() {
                return Err(broken("연결이 끊겼습니다"));
            }
            let buffer = buffer_of(chunk).map_err(|_| broken("로 보내지 못했습니다"))?;
            let status = self
                .input
                .WriteValueWithOptionAsync(&buffer, option)
                .and_then(|op| op.join())
                .map_err(|_| broken("로 보내지 못했습니다"))?;
            if status != GattCommunicationStatus::Success {
                return Err(broken("로 보내지 못했습니다"));
            }
        }
        Ok(())
    }
}

impl Drop for WindowsBleConn {
    /// 붙은 표시를 먼저 지워 다시 붙기를 막지 않는다. 끊기지 않았을 때만 폰에게 알림 끄기를 알린다
    /// (끊긴 링크에 쓰면 윈도우 GATT 제한 시간만큼 막힌다). 연 객체는 parts 가 닫는다.
    fn drop(&mut self) {
        self.hub.lock().connected.remove(&self.address);
        self.hub.changed.notify_all();
        let _ = self.output.RemoveValueChanged(self.token);
        if !self.disconnected() {
            let _ = self
                .output
                .WriteClientCharacteristicConfigurationDescriptorAsync(
                    GattClientCharacteristicConfigurationDescriptorValue::None,
                )
                .and_then(|op| op.join());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_uuids_parse() {
        let address = 0x0123_4567_89AB;
        assert_eq!(id_of(address), "ble:0123456789AB");
        assert_eq!(address_of(&id_of(address)), Some(address));
        assert_eq!(address_of("ble:zz"), None);
        assert_eq!(address_of("R5KL"), None);
        assert_eq!(
            guid(BLE_SERVICE).to_u128(),
            0x5d1d5e5c_7a3b_4c1e_9f20_0b1e5d35c001
        );
    }
}
