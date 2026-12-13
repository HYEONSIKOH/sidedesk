//! 폰 앱(Kotlin, Swift)이 쓰는 연결.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::{
    Body, CommandResult, Event, Identity, KEY_LEN, KillProcess, Location, Performance, Process,
    Processes, Role, Session, SessionError, Subscribe, place_tenths,
};

#[derive(uniffi::Record)]
pub struct KeyPair {
    pub private_key: Vec<u8>,
    pub public_key: Vec<u8>,
}

#[uniffi::export]
pub fn generate_key_pair() -> KeyPair {
    let identity = Identity::generate();
    KeyPair {
        private_key: identity.private.to_vec(),
        public_key: identity.public.to_vec(),
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum PhoneEvent {
    PairingCode {
        code: String,
    },
    Paired {
        computer_key: Vec<u8>,
    },
    Ready {
        computer_key: Vec<u8>,
    },
    ComputerName {
        name: String,
    },
    Performance {
        value: PerformanceInfo,
    },
    Processes {
        items: Vec<ProcessInfo>,
    },
    CommandResult {
        request_id: u64,
        ok: bool,
        reason: String,
    },
    Weather {
        value: WeatherInfo,
    },
    AiSessions {
        items: Vec<AiSessionInfo>,
    },
    AiAlert {
        value: AiAlertInfo,
    },
    Forge {
        github: Option<ForgeInfo>,
        gitlab: Option<ForgeInfo>,
    },
    /// book 은 이 컴퓨터의 단축키 장부 번호. 실행할 때 그대로 돌려준다.
    Shortcuts {
        book: u64,
        items: Vec<ShortcutInfo>,
    },
    NowPlaying {
        value: NowPlayingInfo,
    },
    /// 앨범 그림. 해시로 기억해 두었다가 NowPlaying.artwork 와 맞춰 쓴다.
    Artwork {
        hash: u64,
        jpeg: Vec<u8>,
    },
    Volume {
        value: VolumeInfo,
    },
    /// 컴퓨터가 새 폰 앱을 보내려 한다. 받을지 정해 `app_ack` 로 답한다.
    AppOffer {
        version: String,
        size: u64,
        sha256: Vec<u8>,
    },
    /// 새 폰 앱 조각
    AppChunk {
        offset: u64,
        data: Vec<u8>,
    },
}

/// 폰에 보이는 자료. 시계는 폰이 혼자 그리므로 없다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum View {
    Performance,
    Processes,
    Weather,
    /// 큰 화면이면 세션과 GitHub/GitLab, 작은 칸이면 세션만
    Ai,
    Shortcuts,
    Music,
}

impl From<View> for crate::View {
    fn from(view: View) -> Self {
        match view {
            View::Performance => Self::Performance,
            View::Processes => Self::Processes,
            View::Weather => Self::Weather,
            View::Ai => Self::Ai,
            View::Shortcuts => Self::Shortcuts,
            View::Music => Self::Music,
        }
    }
}

/// 비율은 0~100, 네트워크는 초당 바이트.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PerformanceInfo {
    pub cpu: f32,
    pub gpu: Option<f32>,
    pub memory: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub disk: f32,
    pub net_down: u64,
    pub net_up: u64,
}

impl From<Performance> for PerformanceInfo {
    fn from(p: Performance) -> Self {
        Self {
            cpu: p.cpu,
            gpu: p.gpu,
            memory: p.memory,
            memory_used: p.memory_used,
            memory_total: p.memory_total,
            disk: p.disk,
            net_down: p.net_down,
            net_up: p.net_up,
        }
    }
}

/// cpu 는 코어 하나가 100, memory 는 바이트, started_at 은 유닉스 밀리초.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu: f32,
    pub memory: u64,
    pub started_at: u64,
}

impl From<Process> for ProcessInfo {
    fn from(p: Process) -> Self {
        Self {
            pid: p.pid,
            name: p.name,
            cpu: p.cpu,
            memory: p.memory,
            started_at: p.started_at,
        }
    }
}

/// 기기의 위치. 반올림은 core 가 한다.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Sky {
    Unknown,
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Shower,
    Thunderstorm,
}

impl From<crate::Sky> for Sky {
    fn from(sky: crate::Sky) -> Self {
        match sky {
            crate::Sky::Unknown => Self::Unknown,
            crate::Sky::Clear => Self::Clear,
            crate::Sky::PartlyCloudy => Self::PartlyCloudy,
            crate::Sky::Cloudy => Self::Cloudy,
            crate::Sky::Fog => Self::Fog,
            crate::Sky::Drizzle => Self::Drizzle,
            crate::Sky::Rain => Self::Rain,
            crate::Sky::Snow => Self::Snow,
            crate::Sky::Shower => Self::Shower,
            crate::Sky::Thunderstorm => Self::Thunderstorm,
        }
    }
}

/// 날씨를 실제로 받은 곳. Unknown 이면 출처를 숨긴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WeatherSource {
    Unknown,
    Kma,
    OpenMeteo,
}

impl From<crate::Provider> for WeatherSource {
    fn from(provider: crate::Provider) -> Self {
        match provider {
            crate::Provider::Unknown => Self::Unknown,
            crate::Provider::Kma => Self::Kma,
            crate::Provider::OpenMeteo => Self::OpenMeteo,
        }
    }
}

/// 기온은 °C, fetched_at 은 받은 시각(유닉스 밀리초).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WeatherInfo {
    pub temperature: f32,
    pub sky: Sky,
    pub high: f32,
    pub low: f32,
    pub is_day: bool,
    pub fetched_at: u64,
    pub source: WeatherSource,
}

impl From<crate::Weather> for WeatherInfo {
    fn from(w: crate::Weather) -> Self {
        Self {
            temperature: w.temperature,
            sky: crate::Sky::try_from(w.sky)
                .unwrap_or(crate::Sky::Unknown)
                .into(),
            high: w.high,
            low: w.low,
            is_day: w.is_day,
            fetched_at: w.fetched_at,
            source: crate::Provider::try_from(w.provider)
                .unwrap_or(crate::Provider::Unknown)
                .into(),
        }
    }
}

macro_rules! mirror {
    ($name:ident, $from:path, $($variant:ident),+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            fn from_wire(value: i32) -> Self {
                use $from as Wire;
                match Wire::try_from(value) {
                    $(Ok(Wire::$variant) => Self::$variant,)+
                    Err(_) => Self::Unknown,
                }
            }
        }
    };
}

mirror!(AiTool, crate::AiTool, Unknown, ClaudeCode, Codex);
mirror!(AiState, crate::AiState, Unknown, Working, Waiting, Done);
mirror!(AiAlertKind, crate::AiAlertKind, Unknown, Done, Waiting);
mirror!(
    ForgeState,
    crate::ForgeState,
    Unknown,
    Ok,
    Missing,
    SignedOut,
    Failed
);

/// None 이면 재생 중인 것이 없음. 모르는 값도 None.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MusicPlayer {
    None,
    Music,
    Spotify,
    System,
}

impl MusicPlayer {
    fn from_wire(value: i32) -> Self {
        match crate::MusicPlayer::try_from(value) {
            Ok(crate::MusicPlayer::Music) => Self::Music,
            Ok(crate::MusicPlayer::Spotify) => Self::Spotify,
            Ok(crate::MusicPlayer::System) => Self::System,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MusicAction {
    PlayPause,
    Next,
    Previous,
    SetVolume,
}

impl From<MusicAction> for crate::MusicAction {
    fn from(action: MusicAction) -> Self {
        match action {
            MusicAction::PlayPause => Self::PlayPause,
            MusicAction::Next => Self::Next,
            MusicAction::Previous => Self::Previous,
            MusicAction::SetVolume => Self::SetVolume,
        }
    }
}

/// player 가 None 이면 재생 중인 곡 없음. position_ms 는 보낸 순간의 위치.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NowPlayingInfo {
    pub player: MusicPlayer,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub artwork: u64,
    pub playing: bool,
    pub position_ms: u64,
    pub measured_at: u64,
    pub can_play: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

impl From<crate::NowPlaying> for NowPlayingInfo {
    fn from(n: crate::NowPlaying) -> Self {
        Self {
            player: MusicPlayer::from_wire(n.player),
            title: n.title,
            artist: n.artist,
            album: n.album,
            duration_ms: n.duration_ms,
            artwork: n.artwork,
            playing: n.playing,
            position_ms: n.position_ms,
            measured_at: n.measured_at,
            can_play: n.can_play,
            can_next: n.can_next,
            can_previous: n.can_previous,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VolumeInfo {
    pub available: bool,
    pub level: u32,
    pub muted: bool,
    pub settable: bool,
}

impl From<crate::Volume> for VolumeInfo {
    fn from(v: crate::Volume) -> Self {
        Self {
            available: v.available,
            level: v.level,
            muted: v.muted,
            settable: v.settable,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ShortcutToggle {
    /// 상태 없는 버튼
    None,
    On,
    Off,
}

/// icon, color 는 이름표. system 이면 시스템 동작(그림만 그리는 칸).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ShortcutInfo {
    pub id: u32,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub toggle: ShortcutToggle,
    pub system: bool,
}

impl From<crate::ShortcutItem> for ShortcutInfo {
    fn from(s: crate::ShortcutItem) -> Self {
        Self {
            id: s.id,
            name: s.name,
            icon: s.icon,
            color: s.color,
            toggle: match crate::ShortcutToggle::try_from(s.toggle) {
                Ok(crate::ShortcutToggle::On) => ShortcutToggle::On,
                Ok(crate::ShortcutToggle::Off) => ShortcutToggle::Off,
                _ => ShortcutToggle::None,
            },
            system: s.system,
        }
    }
}

/// since 는 지금 상태가 된 때(유닉스 밀리초)
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AiSessionInfo {
    pub id: String,
    pub tool: AiTool,
    pub title: String,
    pub project: String,
    pub state: AiState,
    pub since: u64,
    pub open: bool,
    /// 폰에서 답할 수 있는 선택지 질문
    pub ask: Option<AiAskInfo>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AiAskInfo {
    pub id: String,
    pub questions: Vec<AiQuestionInfo>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AiQuestionInfo {
    pub question: String,
    pub header: String,
    pub options: Vec<AiOptionInfo>,
    pub multi: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AiOptionInfo {
    pub label: String,
    pub description: String,
}

/// 질문 하나에 고른 선택지
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AiAnswerInfo {
    pub question: String,
    pub labels: Vec<String>,
}

impl From<crate::AiAsk> for AiAskInfo {
    fn from(a: crate::AiAsk) -> Self {
        Self {
            id: a.id,
            questions: a
                .questions
                .into_iter()
                .map(|q| AiQuestionInfo {
                    question: q.question,
                    header: q.header,
                    options: q
                        .options
                        .into_iter()
                        .map(|o| AiOptionInfo {
                            label: o.label,
                            description: o.description,
                        })
                        .collect(),
                    multi: q.multi,
                })
                .collect(),
        }
    }
}

impl From<crate::AiSession> for AiSessionInfo {
    fn from(s: crate::AiSession) -> Self {
        Self {
            id: s.id,
            tool: AiTool::from_wire(s.tool),
            title: s.title,
            project: s.project,
            state: AiState::from_wire(s.state),
            since: s.since,
            open: s.open,
            ask: s.ask.map(Into::into),
        }
    }
}

/// at 은 바뀜이 일어난 때(유닉스 밀리초)
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AiAlertInfo {
    pub id: u64,
    pub session_id: String,
    pub title: String,
    pub kind: AiAlertKind,
    pub at: u64,
}

impl From<crate::AiAlert> for AiAlertInfo {
    fn from(a: crate::AiAlert) -> Self {
        Self {
            id: a.id,
            session_id: a.session_id,
            title: a.title,
            kind: AiAlertKind::from_wire(a.kind),
            at: a.at,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ForgeInfo {
    pub state: ForgeState,
    pub reviews: u32,
    pub mine: u32,
    pub notices: u32,
}

impl From<crate::ForgeCounts> for ForgeInfo {
    fn from(c: crate::ForgeCounts) -> Self {
        Self {
            state: ForgeState::from_wire(c.state),
            reviews: c.reviews,
            mine: c.mine,
            notices: c.notices,
        }
    }
}

/// 이 접속에서 마지막으로 보낸 위치
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sent {
    Never,
    Nowhere,
    At(i32, i32),
}

/// 명령 번호. 같은 명령을 다시 보낼 때는 같은 번호를 쓴다.
#[uniffi::export]
pub fn new_request_id() -> u64 {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).expect("난수를 얻지 못함");
    u64::from_le_bytes(bytes)
}

#[derive(Debug, PartialEq, thiserror::Error, uniffi::Error)]
pub enum LinkError {
    #[error("버전이 다름")]
    Version { mine: u8, theirs: u8 },
    #[error("등록되지 않은 컴퓨터")]
    NotPaired,
    #[error("등록을 취소함")]
    Rejected,
    #[error("{reason}")]
    Broken { reason: String },
}

impl From<SessionError> for LinkError {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Version { mine, theirs } => Self::Version { mine, theirs },
            SessionError::NotPaired => Self::NotPaired,
            SessionError::Rejected => Self::Rejected,
            SessionError::Broken(reason) => Self::Broken {
                reason: reason.to_owned(),
            },
        }
    }
}

fn key(bytes: &[u8]) -> Result<[u8; KEY_LEN], LinkError> {
    bytes.try_into().map_err(|_| LinkError::Broken {
        reason: "키 길이가 틀림".to_owned(),
    })
}

/// 접속 하나를 맡는다. 새로 접속되면 새로 만든다.
#[derive(uniffi::Object)]
pub struct PhoneSession {
    session: Mutex<Session>,
    sent: Mutex<Sent>,
}

/// 블루투스 알림 신호의 서비스 데이터(PSM + 알림 신호 지문).
#[uniffi::export]
pub fn ble_service_data(psm: u16, public_key: Vec<u8>) -> Result<Vec<u8>, LinkError> {
    Ok(crate::service_data(psm, &key(&public_key)?))
}

#[uniffi::export]
pub fn ble_service_uuid() -> String {
    crate::BLE_SERVICE.to_owned()
}

/// GATT 통로: 컴퓨터가 쓰는 특성 UUID
#[uniffi::export]
pub fn ble_data_in_uuid() -> String {
    crate::BLE_DATA_IN.to_owned()
}

/// GATT 통로: 폰이 알리는 특성 UUID
#[uniffi::export]
pub fn ble_data_out_uuid() -> String {
    crate::BLE_DATA_OUT.to_owned()
}

/// 스캔 응답에 싣는 기종 이름 서비스 UUID
#[uniffi::export]
pub fn ble_model_uuid() -> String {
    crate::BLE_MODEL.to_owned()
}

/// 스캔 응답의 기종 이름 서비스 데이터(자리에 맞게 자름)
#[uniffi::export]
pub fn ble_model_data(model: String) -> Vec<u8> {
    crate::model_data(&model)
}

#[uniffi::export]
impl PhoneSession {
    #[uniffi::constructor]
    pub fn new(
        private_key: Vec<u8>,
        public_key: Vec<u8>,
        computers: Vec<Vec<u8>>,
        allow_pairing: bool,
    ) -> Result<Arc<Self>, LinkError> {
        let identity = Identity {
            private: key(&private_key)?,
            public: key(&public_key)?,
        };
        let trusted = computers
            .iter()
            .map(|computer| key(computer))
            .collect::<Result<_, _>>()?;
        let session = Session::new(Role::Phone, &identity, trusted, false);
        let session = if allow_pairing {
            session
        } else {
            session.refusing_pairing()
        };
        Ok(Arc::new(Self {
            session: Mutex::new(session),
            sent: Mutex::new(Sent::Never),
        }))
    }

    /// 연결 전에 기종 이름을 정한다. 컴퓨터 목록에 이 이름이 나온다.
    pub fn set_name(&self, name: String) {
        self.lock().set_name(&name);
    }

    /// 연결 전에 앱 버전을 정한다. 컴퓨터가 폰 앱 업데이트가 필요한지 본다.
    pub fn set_app_version(&self, version: String) {
        self.lock().set_app_version(&version);
    }

    /// 연결 전에 기기 고유값을 정한다. 컴퓨터 기기 목록에 이 값이 나온다.
    pub fn set_device_id(&self, id: String) {
        self.lock().set_device_id(&id);
    }

    /// 받은 만큼과 상태를 알린다. step: 0 더 받음, 1 설치 창 띄움, 2 받지 않음
    pub fn app_ack(&self, received: u64, step: u8, reason: String) -> Result<(), LinkError> {
        let step = match step {
            1 => crate::AppStep::Installing,
            2 => crate::AppStep::Refused,
            _ => crate::AppStep::Receiving,
        };
        Ok(self.lock().send(Body::AppAck(crate::AppAck {
            received,
            step: step as i32,
            reason,
        }))?)
    }

    pub fn feed(&self, bytes: Vec<u8>) -> Result<(), LinkError> {
        Ok(self.lock().feed(&bytes)?)
    }

    pub fn take_output(&self) -> Vec<u8> {
        self.lock().take_output()
    }

    pub fn next_event(&self) -> Option<PhoneEvent> {
        let sent = *lock(&self.sent);
        let mut session = self.lock();
        loop {
            return match session.next_event()? {
                Event::PairingCode(code) => Some(PhoneEvent::PairingCode { code }),
                Event::Paired { peer } => Some(PhoneEvent::Paired {
                    computer_key: peer.to_vec(),
                }),
                Event::Ready { peer } => Some(PhoneEvent::Ready {
                    computer_key: peer.to_vec(),
                }),
                Event::Message(Body::Hello(hello)) => Some(PhoneEvent::ComputerName {
                    name: hello.computer_name,
                }),
                Event::Message(Body::Performance(value)) => Some(PhoneEvent::Performance {
                    value: value.into(),
                }),
                Event::Message(Body::Processes(Processes { items })) => {
                    Some(PhoneEvent::Processes {
                        items: items.into_iter().map(Into::into).collect(),
                    })
                }
                Event::Message(Body::CommandResult(CommandResult {
                    request_id,
                    ok,
                    reason,
                })) => Some(PhoneEvent::CommandResult {
                    request_id,
                    ok,
                    reason,
                }),
                // 날씨는 컴퓨터가 고른 위치(컴퓨터 위치, 모르면 폰이 보낸 위치)의 값이라 그대로 올린다.
                Event::Message(Body::Weather(weather)) => Some(PhoneEvent::Weather {
                    value: weather.into(),
                }),
                Event::Message(Body::AiSessions(sessions)) => Some(PhoneEvent::AiSessions {
                    items: sessions.items.into_iter().map(Into::into).collect(),
                }),
                Event::Message(Body::AiAlert(alert)) => Some(PhoneEvent::AiAlert {
                    value: alert.into(),
                }),
                Event::Message(Body::Shortcuts(shortcuts)) => Some(PhoneEvent::Shortcuts {
                    book: shortcuts.book,
                    items: shortcuts.items.into_iter().map(Into::into).collect(),
                }),
                Event::Message(Body::NowPlaying(now)) => {
                    Some(PhoneEvent::NowPlaying { value: now.into() })
                }
                Event::Message(Body::Artwork(art)) => Some(PhoneEvent::Artwork {
                    hash: art.hash,
                    jpeg: art.jpeg,
                }),
                Event::Message(Body::AppOffer(offer)) => Some(PhoneEvent::AppOffer {
                    version: offer.version,
                    size: offer.size,
                    sha256: offer.sha256,
                }),
                Event::Message(Body::AppChunk(chunk)) => Some(PhoneEvent::AppChunk {
                    offset: chunk.offset,
                    data: chunk.data,
                }),
                Event::Message(Body::Volume(volume)) => Some(PhoneEvent::Volume {
                    value: volume.into(),
                }),
                Event::Message(Body::Forge(forge)) => Some(PhoneEvent::Forge {
                    github: forge.github.map(Into::into),
                    gitlab: forge.gitlab.map(Into::into),
                }),
                Event::Message(_) => continue,
            };
        }
    }

    pub fn confirm(&self, same: bool) -> Result<(), LinkError> {
        Ok(self.lock().confirm(same)?)
    }

    /// 지금 보이는 것 전체를 알린다. 바뀔 때마다, 다시 붙을 때마다 보낸다.
    /// 화면이 꺼지거나 앱이 뒤로 가면 `main` 없이 빈 `tiles` 로 보낸다.
    pub fn subscribe(&self, main: Option<View>, tiles: Vec<View>) -> Result<(), LinkError> {
        let main = main.map_or(crate::View::Nothing, Into::into) as i32;
        let tiles = tiles
            .into_iter()
            .map(|view| crate::View::from(view) as i32)
            .collect();
        Ok(self
            .lock()
            .send(Body::Subscribe(Subscribe { main, tiles }))?)
    }

    /// 위치를 알린다. null 은 위치 없음(권한 없음). 반올림은 여기서 한다.
    /// 이 접속에서 마지막으로 보낸 것과 같으면 보내지 않는다.
    pub fn send_location(&self, place: Option<Place>) -> Result<(), LinkError> {
        let next = match place.and_then(|p| place_tenths(p.latitude, p.longitude)) {
            Some((latitude, longitude)) => Sent::At(latitude, longitude),
            None => Sent::Nowhere,
        };
        let mut sent = lock(&self.sent);
        if *sent == next {
            return Ok(());
        }
        let location = match next {
            Sent::At(latitude, longitude) => Location {
                latitude_tenths: Some(latitude),
                longitude_tenths: Some(longitude),
            },
            _ => Location::default(),
        };
        self.lock().send(Body::Location(location))?;
        *sent = next;
        Ok(())
    }

    /// 단축키를 실행한다. book 은 그 목록을 받을 때 온 값. 결과는 `CommandResult` 로 온다.
    pub fn run_shortcut(
        &self,
        request_id: u64,
        shortcut_id: u32,
        book: u64,
    ) -> Result<(), LinkError> {
        Ok(self.lock().send(Body::RunShortcut(crate::RunShortcut {
            request_id,
            shortcut_id,
            book,
        }))?)
    }

    /// 음악 조작. level 은 SetVolume 일 때 0~100. 결과는 `CommandResult` 로 온다.
    pub fn music_command(
        &self,
        request_id: u64,
        action: MusicAction,
        level: u32,
    ) -> Result<(), LinkError> {
        Ok(self.lock().send(Body::MusicCommand(crate::MusicCommand {
            request_id,
            action: crate::MusicAction::from(action) as i32,
            level: level.min(100),
        }))?)
    }

    /// 선택지 질문에 답한다. ask_id 는 세션에 온 질문 묶음의 id. 결과는 `CommandResult` 로 온다.
    pub fn answer_ask(
        &self,
        request_id: u64,
        ask_id: String,
        answers: Vec<AiAnswerInfo>,
    ) -> Result<(), LinkError> {
        Ok(self.lock().send(Body::AnswerAsk(crate::AnswerAsk {
            request_id,
            ask_id,
            answers: answers
                .into_iter()
                .map(|a| crate::AiAnswer {
                    question: a.question,
                    labels: a.labels,
                })
                .collect(),
        }))?)
    }

    /// 사람이 한 번 더 확인한 뒤에 부른다. 결과는 `CommandResult` 로 온다.
    pub fn kill_process(
        &self,
        request_id: u64,
        pid: u32,
        started_at: u64,
    ) -> Result<(), LinkError> {
        Ok(self.lock().send(Body::KillProcess(KillProcess {
            request_id,
            pid,
            started_at,
        }))?)
    }
}

impl PhoneSession {
    fn lock(&self) -> MutexGuard<'_, Session> {
        lock(&self.session)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|lock| lock.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Hello;

    #[test]
    fn a_known_computer_sends_its_name() {
        let computer = Identity::generate();
        let phone = generate_key_pair();
        let phone_key: [u8; KEY_LEN] = phone.public_key.clone().try_into().unwrap();
        let session = PhoneSession::new(
            phone.private_key,
            phone.public_key,
            vec![computer.public.to_vec()],
            true,
        )
        .unwrap();
        let mut c = Session::new(Role::Computer, &computer, vec![phone_key], false);
        for _ in 0..3 {
            session.feed(c.take_output()).unwrap();
            c.feed(&session.take_output()).unwrap();
        }
        c.send(Body::Hello(Hello {
            computer_name: "맥".into(),
        }))
        .unwrap();
        session.feed(c.take_output()).unwrap();
        assert_eq!(
            session.next_event(),
            Some(PhoneEvent::Ready {
                computer_key: computer.public.to_vec()
            })
        );
        assert_eq!(
            session.next_event(),
            Some(PhoneEvent::ComputerName { name: "맥".into() })
        );
    }

    #[test]
    fn subscribes_kills_and_reads_values() {
        let computer = Identity::generate();
        let phone = generate_key_pair();
        let phone_key: [u8; KEY_LEN] = phone.public_key.clone().try_into().unwrap();
        let session = PhoneSession::new(
            phone.private_key,
            phone.public_key,
            vec![computer.public.to_vec()],
            true,
        )
        .unwrap();
        let mut c = Session::new(Role::Computer, &computer, vec![phone_key], false);
        for _ in 0..3 {
            session.feed(c.take_output()).unwrap();
            c.feed(&session.take_output()).unwrap();
        }
        session
            .subscribe(Some(View::Processes), vec![View::Performance])
            .unwrap();
        session.kill_process(9, 42, 1_000).unwrap();
        c.feed(&session.take_output()).unwrap();
        let mut got = Vec::new();
        while let Some(event) = c.next_event() {
            got.push(event);
        }
        assert!(got.contains(&Event::Message(Body::Subscribe(Subscribe {
            main: crate::View::Processes as i32,
            tiles: vec![crate::View::Performance as i32],
        }))));
        assert!(got.contains(&Event::Message(Body::KillProcess(KillProcess {
            request_id: 9,
            pid: 42,
            started_at: 1_000,
        }))));
        c.send(Body::Performance(Performance {
            cpu: 12.5,
            gpu: None,
            ..Default::default()
        }))
        .unwrap();
        session.feed(c.take_output()).unwrap();
        assert!(matches!(
            session.next_event(),
            Some(PhoneEvent::Ready { .. })
        ));
        assert!(matches!(
            session.next_event(),
            Some(PhoneEvent::Performance { value }) if value.cpu == 12.5 && value.gpu.is_none()
        ));
        assert_ne!(new_request_id(), new_request_id());
    }

    fn ready() -> (Arc<PhoneSession>, Session) {
        let computer = Identity::generate();
        let phone = generate_key_pair();
        let phone_key: [u8; KEY_LEN] = phone.public_key.clone().try_into().unwrap();
        let session = PhoneSession::new(
            phone.private_key,
            phone.public_key,
            vec![computer.public.to_vec()],
            true,
        )
        .unwrap();
        let mut c = Session::new(Role::Computer, &computer, vec![phone_key], false);
        for _ in 0..3 {
            session.feed(c.take_output()).unwrap();
            c.feed(&session.take_output()).unwrap();
        }
        assert!(matches!(
            session.next_event(),
            Some(PhoneEvent::Ready { .. })
        ));
        (session, c)
    }

    fn locations(session: &PhoneSession, c: &mut Session) -> Vec<Location> {
        c.feed(&session.take_output()).unwrap();
        std::iter::from_fn(|| c.next_event())
            .filter_map(|event| match event {
                Event::Message(Body::Location(location)) => Some(location),
                _ => None,
            })
            .collect()
    }

    fn weather(latitude: i32, longitude: i32) -> Body {
        Body::Weather(crate::Weather {
            temperature: 3.5,
            latitude_tenths: latitude,
            longitude_tenths: longitude,
            provider: crate::Provider::Kma as i32,
            ..Default::default()
        })
    }

    #[test]
    fn location_is_rounded_once_and_not_repeated() {
        let (session, mut c) = ready();
        let seoul = Place {
            latitude: 37.5665,
            longitude: 126.978,
        };
        session.send_location(Some(seoul)).unwrap();
        session.send_location(Some(seoul)).unwrap();
        session
            .send_location(Some(Place {
                latitude: 37.6,
                longitude: 127.0,
            }))
            .unwrap();
        assert_eq!(
            locations(&session, &mut c),
            [Location {
                latitude_tenths: Some(376),
                longitude_tenths: Some(1270),
            }]
        );
        session
            .send_location(Some(Place {
                latitude: f64::NAN,
                longitude: 127.0,
            }))
            .unwrap();
        session.send_location(None).unwrap();
        assert_eq!(locations(&session, &mut c), [Location::default()]);
    }

    #[test]
    fn weather_comes_up_wherever_the_computer_chose() {
        let (session, mut c) = ready();
        // 폰이 위치를 보내지 않았어도(실내, 비행기 모드) 컴퓨터 위치의 날씨를 올린다.
        c.send(weather(376, 1270)).unwrap();
        session.feed(c.take_output()).unwrap();
        assert!(matches!(
            session.next_event(),
            Some(PhoneEvent::Weather { .. })
        ));
        session
            .send_location(Some(Place {
                latitude: 35.1,
                longitude: 129.0,
            }))
            .unwrap();
        c.send(weather(376, 1270)).unwrap();
        session.feed(c.take_output()).unwrap();
        assert!(
            matches!(session.next_event(), Some(PhoneEvent::Weather { .. })),
            "보낸 위치와 달라도"
        );
        assert_eq!(session.next_event(), None);
    }

    #[test]
    fn ai_messages_come_up() {
        let (session, mut c) = ready();
        session.subscribe(Some(View::Ai), vec![]).unwrap();
        c.feed(&session.take_output()).unwrap();
        assert!(std::iter::from_fn(|| c.next_event()).any(|e| e
            == Event::Message(Body::Subscribe(Subscribe {
                main: crate::View::Ai as i32,
                tiles: vec![],
            }))));
        c.send(Body::AiSessions(crate::AiSessions {
            items: vec![crate::AiSession {
                id: "abc".into(),
                tool: crate::AiTool::Codex as i32,
                title: "제목".into(),
                project: "폴더".into(),
                state: 42,
                since: 5,
                open: true,
                ask: Some(crate::AiAsk {
                    id: "q1".into(),
                    questions: vec![crate::AiQuestion {
                        question: "어느 쪽?".into(),
                        header: "방식".into(),
                        options: vec![crate::AiOption {
                            label: "가".into(),
                            description: "설명".into(),
                        }],
                        multi: true,
                    }],
                }),
            }],
        }))
        .unwrap();
        c.send(Body::AiAlert(crate::AiAlert {
            id: 1,
            session_id: "abc".into(),
            title: "제목".into(),
            kind: crate::AiAlertKind::Waiting as i32,
            at: 9,
        }))
        .unwrap();
        c.send(Body::Forge(crate::Forge {
            github: Some(crate::ForgeCounts {
                state: crate::ForgeState::Ok as i32,
                reviews: 1,
                mine: 2,
                notices: 3,
            }),
            gitlab: None,
        }))
        .unwrap();
        session.feed(c.take_output()).unwrap();
        let Some(PhoneEvent::AiSessions { items }) = session.next_event() else {
            panic!("세션 목록이 와야 함");
        };
        assert_eq!(items[0].tool, AiTool::Codex);
        // 모르는 상태 값은 Unknown
        assert_eq!(items[0].state, AiState::Unknown);
        let ask = items[0].ask.clone().expect("질문이 와야 함");
        assert_eq!(ask.id, "q1");
        assert!(ask.questions[0].multi);
        assert_eq!(ask.questions[0].options[0].label, "가");
        assert!(matches!(
            session.next_event(),
            Some(PhoneEvent::AiAlert { value }) if value.kind == AiAlertKind::Waiting && value.at == 9
        ));
        assert_eq!(
            session.next_event(),
            Some(PhoneEvent::Forge {
                github: Some(ForgeInfo {
                    state: ForgeState::Ok,
                    reviews: 1,
                    mine: 2,
                    notices: 3
                }),
                gitlab: None,
            })
        );
    }

    #[test]
    fn answers_go_out() {
        let (session, mut c) = ready();
        session
            .answer_ask(
                7,
                "q1".into(),
                vec![AiAnswerInfo {
                    question: "어느 쪽?".into(),
                    labels: vec!["가".into(), "나".into()],
                }],
            )
            .unwrap();
        c.feed(&session.take_output()).unwrap();
        assert!(std::iter::from_fn(|| c.next_event()).any(|e| e
            == Event::Message(Body::AnswerAsk(crate::AnswerAsk {
                request_id: 7,
                ask_id: "q1".into(),
                answers: vec![crate::AiAnswer {
                    question: "어느 쪽?".into(),
                    labels: vec!["가".into(), "나".into()],
                }],
            }))));
    }

    #[test]
    fn shortcuts_come_up_and_runs_go_out() {
        let (session, mut c) = ready();
        session.run_shortcut(3, 7, 99).unwrap();
        c.feed(&session.take_output()).unwrap();
        assert!(std::iter::from_fn(|| c.next_event()).any(|e| e
            == Event::Message(Body::RunShortcut(crate::RunShortcut {
                request_id: 3,
                shortcut_id: 7,
                book: 99,
            }))));
        c.send(Body::Shortcuts(crate::Shortcuts {
            book: 99,
            items: vec![crate::ShortcutItem {
                id: 7,
                name: "터미널".into(),
                icon: "terminal".into(),
                color: "slate".into(),
                toggle: 42,
                system: false,
            }],
        }))
        .unwrap();
        session.feed(c.take_output()).unwrap();
        let Some(PhoneEvent::Shortcuts { book, items }) = session.next_event() else {
            panic!("단축키 목록이 와야 함");
        };
        assert_eq!(book, 99);
        assert_eq!(items[0].id, 7);
        assert_eq!(items[0].toggle, ShortcutToggle::None);
    }

    #[test]
    fn music_messages_go_both_ways() {
        let (session, mut c) = ready();
        session
            .music_command(5, MusicAction::SetVolume, 250)
            .unwrap();
        c.feed(&session.take_output()).unwrap();
        assert!(std::iter::from_fn(|| c.next_event()).any(|e| e
            == Event::Message(Body::MusicCommand(crate::MusicCommand {
                request_id: 5,
                action: crate::MusicAction::SetVolume as i32,
                level: 100,
            }))));
        c.send(Body::NowPlaying(crate::NowPlaying {
            player: 99,
            title: "곡".into(),
            playing: true,
            position_ms: 1_000,
            ..Default::default()
        }))
        .unwrap();
        c.send(Body::Artwork(crate::Artwork {
            hash: 7,
            jpeg: vec![1, 2, 3],
        }))
        .unwrap();
        c.send(Body::Volume(crate::Volume {
            available: true,
            level: 40,
            muted: false,
            settable: true,
        }))
        .unwrap();
        session.feed(c.take_output()).unwrap();
        let Some(PhoneEvent::NowPlaying { value }) = session.next_event() else {
            panic!("곡이 와야 함");
        };
        assert_eq!(value.player, MusicPlayer::None);
        assert_eq!(value.title, "곡");
        assert_eq!(
            session.next_event(),
            Some(PhoneEvent::Artwork {
                hash: 7,
                jpeg: vec![1, 2, 3]
            })
        );
        assert!(
            matches!(session.next_event(), Some(PhoneEvent::Volume { value }) if value.level == 40)
        );
    }

    #[test]
    fn rejects_bad_keys() {
        assert!(PhoneSession::new(vec![0; 3], vec![0; 32], Vec::new(), true).is_err());
    }
}
