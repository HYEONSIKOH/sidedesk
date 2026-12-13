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
    GattCommunicationStatus, GattDeviceService, GattSession, GattSessionStatus,
    GattValueChangedEventArgs, GattWriteOption,
};
use windows::Devices::Bluetooth::{
    BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter, IBuffer};
use windows::core::GUID;

use crate::log::note;

/// 이만큼 알림 신호가 안 보이면 목록에서 뺀다(붙어 있는 기기는 빼지 않는다).
/// 붙기에 실패하면 윈도우가 연결을 잠깐 쥐고 있어 폰이 신호를 멈추므로, 그동안에도 다시 붙을 수 있게 넉넉히 둔다.
const GONE: Duration = Duration::from_secs(20);
/// 붙기를 시작하려면 이 안에 알림 신호가 보였어야 한다. 폰은 늘 신호를 내므로 짧게 두어 죽은 옛 주소에 매달리지 않는다.
const FRESH: Duration = Duration::from_secs(3);
/// 붙기 시작 뒤 연결이 잡히길 기다리는 시간
const SESSION_WAIT: Duration = Duration::from_secs(8);
/// 붙기에 실패한 주소를 쉬게 하는 시간
const COOLDOWN: Duration = Duration::from_secs(10);
/// 붙어 있던 폰이 떨어진 뒤 이만큼 SideDesk 신호가 없으면 찾기를 새로 시작한다
const LOST_RESCAN: Duration = Duration::from_secs(10);
/// 주변 어떤 기기의 신호도 이만큼 없으면 찾기가 멈춘 것으로 보고 다시 시작한다
const STALE: Duration = Duration::from_secs(20);
/// 서비스 찾기를 같은 연결에서 해 볼 횟수
const SERVICE_TRIES: u32 = 3;
const READ_WAIT: Duration = Duration::from_millis(250);
const PREFIX: &str = "ble:";
/// 128비트 UUID 서비스 데이터(AD 형식 0x21)
const SERVICE_DATA_128: u8 = 0x21;
/// ATT 머리(3바이트)를 뺀 한 번에 쓸 수 있는 가장 작은 크기
const MIN_CHUNK: usize = 20;
/// 응답 없이 쓰기를 이만큼 하면 한 번은 응답을 받아, 큰 자료를 보낼 때 보내는 줄이 넘쳐 빠지지 않게 한다.
const BARRIER: usize = 8;
/// 한 번에 쓸 수 있는 특성 값의 최대 길이(블루투스 규격). MTU 가 더 커도 이보다 길게 쓰면 안드로이드가 잘라 버린다.
const MAX_VALUE: usize = 512;

fn guid(text: &str) -> GUID {
    GUID::from_u128(u128::from_str_radix(&text.replace('-', ""), 16).expect("UUID"))
}

fn broken(what: &str) -> PortError {
    PortError::new(format!("블루투스 {what}"))
}

/// 실패를 기록 파일에 원인과 함께 적고 화면용 오류를 돌려준다.
fn fail(what: &str, cause: impl std::fmt::Debug) -> PortError {
    note(&format!("실패: {what} ({cause:?})"));
    broken(what)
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
    /// 아무 기기의 알림 신호든 마지막으로 받은 때. 오래 비면 찾기가 멈춘 것이다.
    heard: Option<Instant>,
    /// 붙기에 실패한 주소와 그때. 잠깐 쉬게 해서 그동안 폰의 새 주소 신호를 듣는다.
    failed: HashMap<u64, Instant>,
    /// 붙어 있던 폰이 떨어진 때. 그 뒤로 SideDesk 신호가 안 오면 찾기를 새로 시작한다.
    lost_at: Option<Instant>,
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
}

impl WindowsBleLinks {
    pub fn start() -> Self {
        let hub = Arc::new(Hub::default());
        let watcher = Self::watch_air(&hub);
        match &watcher {
            Ok(_) => note("블루투스 찾기 시작"),
            Err(error) => note(&format!("블루투스 찾기를 시작하지 못함 ({error:?})")),
        }
        if let Err(error) = &watcher {
            hub.lock().problem = Some(format!(
                "블루투스로 기기를 찾지 못합니다({})",
                error.message()
            ));
        }
        if let Ok(watcher) = watcher {
            Self::guard(Arc::clone(&hub), watcher);
        }
        Self { hub }
    }

    /// 찾기가 알림 없이 멈추는 때가 있다(앱을 끝내고 바로 다시 켰을 때 등).
    /// 주변 기기의 신호가 한동안 하나도 안 오면 찾기를 새로 만든다.
    fn guard(hub: Arc<Hub>, first: BluetoothLEAdvertisementWatcher) {
        std::thread::spawn(move || {
            let mut watcher = first;
            let mut since = Instant::now();
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let (heard, lost) = {
                    let mut state = hub.lock();
                    let lost = state.lost_at.filter(|at| at.elapsed() >= LOST_RESCAN);
                    if lost.is_some() {
                        // 다시 시작한 뒤에도 안 보이면 또 이만큼 기다렸다 다시 시작한다.
                        state.lost_at = Some(Instant::now());
                    }
                    (state.heard, lost)
                };
                let quiet = heard.map_or(since.elapsed(), |at| at.elapsed().min(since.elapsed()));
                let why = if quiet >= STALE {
                    format!("{}초 동안 신호가 없어", quiet.as_secs())
                } else if lost.is_some() {
                    format!(
                        "폰이 떨어진 뒤 {}초 동안 보이지 않아",
                        LOST_RESCAN.as_secs()
                    )
                } else {
                    continue;
                };
                let _ = watcher.Stop();
                match Self::watch_air(&hub) {
                    Ok(fresh) => {
                        note(&format!("{why} 찾기를 다시 시작함"));
                        watcher = fresh;
                    }
                    Err(error) => note(&format!("찾기를 다시 시작하지 못함 ({error:?})")),
                }
                since = Instant::now();
            }
        });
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
                state.heard = Some(Instant::now());
                if beacon.is_some() {
                    state.lost_at = None;
                }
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
                if beacon.is_some() && seen.beacon.is_none() && !fresh {
                    note(&format!("지문 받음 {}", id_of(address)));
                }
                if beacon.is_some() {
                    seen.beacon = beacon;
                }
                if name.is_some() {
                    seen.name = name;
                }
                if fresh {
                    note(&format!(
                        "폰 보임 {} 지문={} 이름={:?} 종류={:?} 서비스자료={}",
                        id_of(address),
                        seen.beacon.is_some(),
                        seen.name,
                        args.AdvertisementType().ok(),
                        pairs
                            .iter()
                            .map(|(uuid, data)| format!("{:x}:{}", uuid >> 96, data.len()))
                            .collect::<Vec<_>>()
                            .join(",")
                    ));
                }
                if fresh || before != (seen.beacon, seen.name.clone()) {
                    hub.changed.notify_all();
                }
                Ok(())
            },
        ))?;
        watcher.Stopped(&TypedEventHandler::new(
            |_, args: windows::core::Ref<
                windows::Devices::Bluetooth::Advertisement::BluetoothLEAdvertisementWatcherStoppedEventArgs,
            >| {
                let why = args.as_ref().and_then(|args| args.Error().ok());
                note(&format!("블루투스 찾기가 멈춤 ({why:?})"));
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
        // 폰은 알림 신호를 다시 낼 때마다 주소를 바꾼다. 같은 지문은 한 대로 본다:
        // 붙어 있는 주소가 있으면 그것만, 없으면 가장 최근에 본 주소만 남긴다.
        let mut best: HashMap<[u8; BEACON_LEN], (bool, Instant, u64)> = HashMap::new();
        state.failed.retain(|_, at| at.elapsed() < COOLDOWN);
        for (address, seen) in &state.seen {
            let Some(beacon) = seen.beacon else { continue };
            if state.failed.contains_key(address) {
                continue;
            }
            let rank = (connected.contains(address), seen.last, *address);
            let entry = best.entry(beacon).or_insert(rank);
            if (rank.0, rank.1) > (entry.0, entry.1) {
                *entry = rank;
            }
        }
        let mut phones: Vec<Phone> = state
            .seen
            .iter()
            .filter(|(address, seen)| seen.last.elapsed() < GONE || connected.contains(*address))
            .filter(|(address, _)| {
                state
                    .failed
                    .get(*address)
                    .is_none_or(|at| at.elapsed() >= COOLDOWN)
            })
            .filter(|(address, seen)| {
                seen.beacon
                    .and_then(|beacon| best.get(&beacon))
                    .is_none_or(|(_, _, kept)| kept == *address)
            })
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

    /// 윈도우가 기억한 서비스 목록으로 먼저 붙는다(새로 받는 것이 가장 느리고 자주 실패한다).
    /// 기억한 것이 없거나 폰 앱이 바뀌어 안 맞으면 폰에서 새로 받아 다시 붙는다.
    fn open(&self, address: u64) -> Result<WindowsBleConn, PortError> {
        let began = Instant::now();
        let opened = match self.open_with(address, BluetoothCacheMode::Cached) {
            Ok(conn) => Ok(conn),
            // 연결조차 안 잡혔으면 그 주소는 버린다(폰이 신호를 바꿨을 수 있다). 새로 받아도 소용없다.
            Err((error, false)) => Err(error),
            Err((_, true)) => {
                note("기억한 서비스 목록으로 못 붙어 새로 받음");
                self.open_with(address, BluetoothCacheMode::Uncached)
                    .map_err(|(error, _)| error)
            }
        };
        if opened.is_ok() {
            note(&format!("붙기까지 {}ms", began.elapsed().as_millis()));
        }
        opened
    }

    /// 실패하면 (까닭, 연결은 잡혔는지)
    fn open_with(
        &self,
        address: u64,
        mode: BluetoothCacheMode,
    ) -> Result<WindowsBleConn, (PortError, bool)> {
        let mut reached = false;
        self.try_open(address, mode, &mut reached)
            .map_err(|error| (error, reached))
    }

    fn try_open(
        &self,
        address: u64,
        mode: BluetoothCacheMode,
        reached: &mut bool,
    ) -> Result<WindowsBleConn, PortError> {
        let device = BluetoothLEDevice::FromBluetoothAddressAsync(address)
            .and_then(|op| op.join())
            .map_err(|error| fail("기기를 열지 못했습니다", error))?;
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
            .map_err(|error| fail("기기를 열지 못했습니다", error))?;
        let session = GattSession::FromDeviceIdAsync(&id)
            .and_then(|op| op.join())
            .map_err(|error| fail("연결을 열지 못했습니다", error))?;
        let _ = session.SetMaintainConnection(true);
        // 연결이 실제로 잡히기 전에 서비스를 찾으면 '닿지 않음'이 온다. 잡힐 때까지 조금 기다린다.
        let waited = Instant::now();
        while session.SessionStatus().ok() != Some(GattSessionStatus::Active)
            && waited.elapsed() < SESSION_WAIT
        {
            std::thread::sleep(Duration::from_millis(100));
        }
        if session.SessionStatus().ok() != Some(GattSessionStatus::Active) {
            let _ = session.SetMaintainConnection(false);
            let _ = session.Close();
            return Err(fail(
                "에 연결이 잡히지 않았습니다",
                format!("{}초", SESSION_WAIT.as_secs()),
            ));
        }
        *reached = true;
        note(&format!("연결 잡힘 {}ms", waited.elapsed().as_millis()));
        parts.session = Some(session);
        // 연결이 다 잡히기 전에 찾으면 '닿지 않음'이 자주 온다. 같은 연결에서 몇 번 더 찾는다.
        let mut tries = 0;
        let services = loop {
            tries += 1;
            let services = parts
                .device
                .GetGattServicesForUuidWithCacheModeAsync(guid(BLE_SERVICE), mode)
                .and_then(|op| op.join())
                .map_err(|error| fail("서비스를 찾지 못했습니다", error))?;
            match services.Status().ok() {
                Some(GattCommunicationStatus::Success) => break services,
                Some(GattCommunicationStatus::Unreachable) if tries < SERVICE_TRIES => {
                    note(&format!("서비스 닿지 않음, 다시 찾기 {tries}"));
                    std::thread::sleep(Duration::from_millis(500));
                }
                status => return Err(fail("서비스를 찾지 못했습니다", status)),
            }
        };
        let service = services
            .Services()
            .ok()
            .and_then(|list| list.into_iter().next())
            .ok_or_else(|| {
                fail(
                    "서비스를 찾지 못했습니다(폰 앱을 새 판으로 올리세요)",
                    "서비스 없음",
                )
            })?;
        let service = parts.service.insert(service);
        let characteristic = |uuid: &str| -> Result<GattCharacteristic, PortError> {
            let found = service
                .GetCharacteristicsForUuidWithCacheModeAsync(guid(uuid), mode)
                .and_then(|op| op.join())
                .map_err(|error| fail("통로를 찾지 못했습니다", error))?;
            if found.Status().ok() != Some(GattCommunicationStatus::Success) {
                return Err(fail("통로를 찾지 못했습니다", (uuid, found.Status())));
            }
            found
                .Characteristics()
                .ok()
                .and_then(|list| list.into_iter().next())
                .ok_or_else(|| fail("통로를 찾지 못했습니다(폰 앱을 새 판으로 올리세요)", uuid))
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
            .map_err(|error| fail("통로를 열지 못했습니다", error))?;
        // 폰은 알림이 켜지는 순간을 이 컴퓨터와의 연결 시작으로 본다. 폰이 받지 못하면 실패로 답한다.
        let status = output
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::Notify,
            )
            .and_then(|op| op.join());
        if status.as_ref().ok() != Some(&GattCommunicationStatus::Success) {
            let _ = output.RemoveValueChanged(token);
            return Err(fail(
                "통로를 열지 못했습니다(폰이 다른 연결을 확인하는 중일 수 있습니다)",
                status,
            ));
        }
        if let Some(session) = &parts.session {
            LIVE.lock().unwrap_or_else(|lock| lock.into_inner()).push((
                address,
                session.clone(),
                parts.device.clone(),
            ));
        }
        note(&format!(
            "붙음 {} 최대 조각={:?}",
            id_of(address),
            parts.session.as_ref().map(|session| session.MaxPduSize())
        ));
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

/// 지금 붙어 있는 연결의 세션과 기기. 앱이 끝날 때 직접 놓는다.
static LIVE: Mutex<Vec<(u64, GattSession, BluetoothLEDevice)>> = Mutex::new(Vec::new());

/// 앱이 끝나기 전에 부른다. 놓지 않고 나가면 윈도우가 옛 연결을 1분쯤 붙잡고 다시 붙으려 해서,
/// 다시 켠 앱이 그동안 폰에 붙지 못한다.
pub fn release_all() {
    let live = std::mem::take(&mut *LIVE.lock().unwrap_or_else(|lock| lock.into_inner()));
    for (address, session, device) in live {
        let _ = session.SetMaintainConnection(false);
        let _ = session.Close();
        let _ = device.Close();
        note(&format!("끝내며 놓음 {}", id_of(address)));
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
                return Err(fail("에서 기기가 보이지 않습니다", id));
            }
            // 주소만 바뀐 같은 폰(같은 지문)에 이미 붙어 있으면 또 붙지 않는다.
            let beacon = state.seen.get(&address).and_then(|seen| seen.beacon);
            let twin = state.connected.iter().any(|other| {
                *other != address
                    && beacon.is_some()
                    && state.seen.get(other).and_then(|seen| seen.beacon) == beacon
            });
            if twin || !state.connected.insert(address) {
                return Err(fail("기기에 이미 붙어 있습니다", id));
            }
        }
        self.hub.changed.notify_all();
        note(&format!("붙기 시작 {id}"));
        match self.open(address) {
            Ok(conn) => Ok(Box::new(conn)),
            Err(error) => {
                let mut state = self.hub.lock();
                state.connected.remove(&address);
                state.failed.insert(address, Instant::now());
                drop(state);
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
            Err(_) => {
                note(&format!("받기 끝남 {}", id_of(self.address)));
                Ok(Received::Closed)
            }
        }
    }

    /// 한 번에 보낼 수 있는 크기(합의한 PDU 에서 머리를 뺀 것)로 잘라 쓴다.
    /// 응답 없이 쓰고, 큰 자료는 BARRIER 개마다 응답을 받아 보내는 줄이 넘치지 않게 한다.
    /// 응답 한 번이 1초 가까이 걸리는 PC 가 있어, 작은 메시지까지 기다리면 그동안 폰의 명령을 못 읽는다.
    /// 폰까지 갔는지는 핑과 폰의 15초 침묵 끊기로 안다.
    fn send(&mut self, bytes: &[u8]) -> Result<(), PortError> {
        let pdu = self
            .parts
            .session
            .as_ref()
            .and_then(|session| session.MaxPduSize().ok())
            .unwrap_or(23) as usize;
        let step = pdu.saturating_sub(3).clamp(MIN_CHUNK, MAX_VALUE);
        for (index, chunk) in bytes.chunks(step).enumerate() {
            let confirm = (index + 1) % BARRIER == 0;
            let option = if confirm {
                GattWriteOption::WriteWithResponse
            } else {
                GattWriteOption::WriteWithoutResponse
            };
            if self.disconnected() {
                return Err(fail("연결이 끊겼습니다", "보내는 중"));
            }
            let buffer = buffer_of(chunk).map_err(|error| fail("로 보내지 못했습니다", error))?;
            let status = self
                .input
                .WriteValueWithOptionAsync(&buffer, option)
                .and_then(|op| op.join())
                .map_err(|error| fail("로 보내지 못했습니다", error))?;
            if status != GattCommunicationStatus::Success {
                return Err(fail("로 보내지 못했습니다", status));
            }
        }
        Ok(())
    }
}

impl Drop for WindowsBleConn {
    /// 붙은 표시를 먼저 지워 다시 붙기를 막지 않는다. 끊기지 않았을 때만 폰에게 알림 끄기를 알린다
    /// (끊긴 링크에 쓰면 윈도우 GATT 제한 시간만큼 막힌다). 연 객체는 parts 가 닫는다.
    fn drop(&mut self) {
        note(&format!(
            "떨어짐 {} 끊겨 있었음={}",
            id_of(self.address),
            self.disconnected()
        ));
        LIVE.lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .retain(|(address, _, _)| *address != self.address);
        let mut state = self.hub.lock();
        state.connected.remove(&self.address);
        if state.connected.is_empty() {
            state.lost_at = Some(Instant::now());
        }
        drop(state);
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
