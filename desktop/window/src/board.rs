//! 화면에 보일 상태. 연결 스레드는 `Report`, `Prompt` 로 알리고, 화면은 명령을 보낸다.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use sidedesk_core::{KEY_LEN, beacon};
use sidedesk_domain::{
    Choice, KeyCheck, Keys, Link, Note, PairRequests, Phone, PhoneApp, Prompt, Report, Secret,
    Source, WeatherSetup, is_newer,
};

use crate::json;

/// 짝 맺기를 누른 뒤 숫자가 뜨기까지 기다리는 시간. 숫자가 뜬 뒤의 60초는 연결 쪽이 센다.
const CODE_WAIT: Duration = Duration::from_secs(60);

/// 정보 칸에 보일 이 컴퓨터의 값
pub struct Computer {
    pub name: String,
    pub version: String,
    pub key: [u8; KEY_LEN],
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Connected { key: [u8; KEY_LEN] },
    Lost(String),
    Refused(String),
}

struct Pairing {
    /// 같은 폰을 다시 눌렀을 때 이전 시간 제한이 새 짝 맺기를 닫지 않게 한다.
    round: u64,
    id: String,
    code: Option<String>,
    reply: Option<Sender<bool>>,
}

struct Notice {
    text: String,
    good: bool,
}

/// 폰 앱 보내기 상태
enum AppSend {
    Sending {
        sent: u64,
        total: u64,
    },
    /// 폰에 설치 창이 떴다
    Done,
    Failed(String),
}

#[derive(Default)]
struct State {
    attached: Vec<Phone>,
    status: HashMap<String, Status>,
    pairing: Option<Pairing>,
    rounds: u64,
    notice: Option<Notice>,
    /// 키마다 마지막으로 그 키로 붙었던 폰
    seen: HashMap<[u8; KEY_LEN], String>,
    /// 등록 안 된 USB 기기가 알린 키. 같은 폰의 블루투스 줄을 숨기는 데 쓴다.
    strangers: HashMap<String, [u8; KEY_LEN]>,
    /// 폰마다 알린 폰 앱 버전(옛 앱이면 None)
    app_versions: HashMap<String, Option<String>>,
    /// 폰마다 폰 앱 보내기 상태
    app_sends: HashMap<String, AppSend>,
    /// 블루투스 목록에서 빠진 기기와 처음 빠진 때. 신호를 잠깐 놓쳐 줄이 깜빡이지 않게 잠시 더 보인다.
    ble_missing: HashMap<String, Instant>,
    /// 기기마다 그 기기를 낸 출처
    origin: HashMap<String, Source>,
    /// 출처 자체의 문제(adb 없음, 블루투스 꺼짐)
    problems: HashMap<Source, String>,
    /// 목록을 낸 적 있고 지금 문제 없는 출처
    healthy: HashSet<Source>,
    /// 키 넣기와 지우기마다 올린다. 늦게 끝난 앞 확인이 저장하거나 덮지 않게 한다.
    key_round: u64,
    checking: bool,
    /// 키 확인 결과. 기기 쪽 알림(`notice`)과 따로 보인다.
    key_result: Option<Notice>,
    /// 앱을 까는 중인 기기(adb 일련번호)
    installing: HashSet<String>,
    /// adb 기기마다 폰 앱이 깔려 있는지(모르면 없음)
    apps: HashMap<String, bool>,
    /// 이 컴퓨터 앱의 업데이트 상태
    update: Update,
}

/// 이 컴퓨터 앱(SideDesk)의 업데이트 상태
#[derive(Default, Clone)]
enum Update {
    #[default]
    Unknown,
    Checking,
    Latest,
    Available(String),
    Installing(String),
    /// 확인이나 설치 실패. 설치 실패면 다시 누를 수 있게 버전을 둔다.
    Failed {
        reason: String,
        version: Option<String>,
    },
}

/// 이 컴퓨터 앱을 깃허브 릴리즈에서 새 버전으로 바꾼다.
pub trait SelfUpdate: Send + Sync {
    /// 지금보다 새 버전이 있으면 그 버전
    fn check(&self) -> Result<Option<String>, String>;
    /// 받아서 확인하고 바꿔 끼운다. 성공하면 앱을 끝내고 새 앱이 뜬다(돌아오지 않을 수 있다).
    fn install(&self, version: &str) -> Result<(), String>;
    /// 미리 보기 판(베타)도 새 버전으로 찾는지
    fn beta(&self) -> bool;
    fn set_beta(&self, on: bool) -> Result<(), String>;
}

/// 새 버전 확인 주기
const UPDATE_EVERY: Duration = Duration::from_secs(60 * 60);

/// 안드로이드 기기에 폰 앱을 깐다(임시: 앱에 같이 넣은 APK 를 adb 로).
pub trait AppInstall: Send + Sync {
    fn install(&self, serial: &str) -> Result<(), sidedesk_domain::PortError>;
    /// 폰 앱이 깔려 있는지. 물어보지 못하면 None
    fn has_app(&self, serial: &str) -> Option<bool>;
}

/// 화면에 JSON 을 보내는 함수
type Listener = Box<dyn Fn(String) + Send>;

/// 블루투스 신호를 놓친 기기를 설정 창에 더 보이는 시간
const BLE_HOLD: Duration = Duration::from_secs(10);

/// 클로드 코드 선택지 질문을 폰에서 답하게 하는 훅 켜고 끄기
pub trait ClaudeAnswers: Send + Sync {
    fn on(&self) -> bool;
    fn set(&self, on: bool) -> Result<(), String>;
}

pub struct Board {
    state: Mutex<State>,
    computer: Computer,
    keys: &'static dyn Keys,
    requests: &'static PairRequests,
    changed: Mutex<Option<Listener>>,
    code_wait: Duration,
    weather: Option<&'static dyn WeatherSetup>,
    install: Option<&'static dyn AppInstall>,
    claude: Option<&'static dyn ClaudeAnswers>,
    update: Option<&'static dyn SelfUpdate>,
    /// 폰에 보낼 폰 앱과 '앱 업데이트' 요청
    phone_app: Option<(&'static dyn PhoneApp, &'static PairRequests)>,
    /// 키 저장과 지우기를 한 줄로 세운다. 키체인이 사람에게 물어도 화면 상태 잠금은 잡지 않는다.
    key_io: Mutex<()>,
}

impl Board {
    pub fn new(
        computer: Computer,
        keys: &'static dyn Keys,
        requests: &'static PairRequests,
    ) -> Self {
        Self {
            state: Mutex::default(),
            computer,
            keys,
            requests,
            changed: Mutex::new(None),
            code_wait: CODE_WAIT,
            weather: None,
            install: None,
            claude: None,
            update: None,
            phone_app: None,
            key_io: Mutex::new(()),
        }
    }

    /// 일반 칸의 날씨 설정. 없으면 날씨 줄은 "받지 않음"으로 보인다.
    pub fn with_weather(mut self, setup: &'static dyn WeatherSetup) -> Self {
        self.weather = Some(setup);
        self
    }

    /// 안드로이드 기기에 앱 설치. 없으면 설치 버튼이 보이지 않는다.
    pub fn with_install(mut self, install: &'static dyn AppInstall) -> Self {
        self.install = Some(install);
        self
    }

    /// 일반 칸의 "폰에서 클로드 질문 답하기". 없으면 그 줄이 보이지 않는다.
    pub fn with_claude(mut self, claude: &'static dyn ClaudeAnswers) -> Self {
        self.claude = Some(claude);
        self
    }

    /// 정보 칸의 업데이트 줄. 없으면 그 줄이 보이지 않는다.
    pub fn with_update(mut self, update: &'static dyn SelfUpdate) -> Self {
        self.update = Some(update);
        self
    }

    /// 켤 때 한 번, 그 뒤 한 시간마다 새 버전을 확인한다.
    pub fn run_update_checks(&'static self) {
        if self.update.is_none() {
            return;
        }
        loop {
            self.check_update();
            thread::sleep(UPDATE_EVERY);
        }
    }

    /// 새 버전 확인(잠금 밖에서 인터넷에 묻는다). 바꿔 끼우는 중이면 건너뛴다.
    fn check_update(&self) {
        let Some(update) = self.update else { return };
        {
            let mut state = self.lock();
            if matches!(state.update, Update::Checking | Update::Installing(_)) {
                return;
            }
            state.update = Update::Checking;
        }
        self.publish();
        let result = match update.check() {
            Ok(Some(version)) => Update::Available(version),
            Ok(None) => Update::Latest,
            Err(reason) => Update::Failed {
                reason,
                version: None,
            },
        };
        self.lock().update = result;
        self.publish();
    }

    /// 받은 새 버전으로 바꿔 끼운다. 따로 스레드에서.
    fn start_update(&'static self) {
        let Some(update) = self.update else { return };
        let version = {
            let mut state = self.lock();
            let version = match &state.update {
                Update::Available(version)
                | Update::Failed {
                    version: Some(version),
                    ..
                } => version.clone(),
                _ => return,
            };
            state.update = Update::Installing(version.clone());
            version
        };
        thread::spawn(move || {
            if let Err(reason) = update.install(&version) {
                self.lock().update = Update::Failed {
                    reason,
                    version: Some(version),
                };
                self.publish();
            }
        });
    }

    fn update_json(&self, state: &State) -> String {
        if self.update.is_none() {
            return "null".to_owned();
        }
        let (step, version, reason) = match &state.update {
            Update::Unknown => ("unknown", None, None),
            Update::Checking => ("checking", None, None),
            Update::Latest => ("latest", None, None),
            Update::Available(version) => ("available", Some(version.as_str()), None),
            Update::Installing(version) => ("installing", Some(version.as_str()), None),
            Update::Failed { reason, version } => {
                ("failed", version.as_deref(), Some(reason.as_str()))
            }
        };
        let beta = self.update.is_some_and(|update| update.beta());
        json::object(&[
            ("step", json::text(step)),
            ("version", json::optional(version)),
            ("reason", json::optional(reason)),
            ("beta", beta.to_string()),
        ])
    }

    /// 폰 앱 보내기. 없으면 '앱 업데이트'를 보이지 않는다.
    pub fn with_phone_app(
        mut self,
        app: &'static dyn PhoneApp,
        requests: &'static PairRequests,
    ) -> Self {
        self.phone_app = Some((app, requests));
        self
    }

    /// 이 폰에 지금 PC 가 가진 폰 앱이 더 새것인가(폰이 버전을 알린 붙은 폰만)
    fn app_behind(&self, state: &State, id: &str) -> bool {
        let Some((app, _)) = self.phone_app else {
            return false;
        };
        let Some(Some(current)) = state.app_versions.get(id) else {
            return false;
        };
        app.version()
            .is_some_and(|offered| is_newer(&offered, current))
    }

    /// 연결이 끊기면 보내던 것은 실패로 바꾸고 남은 요청도 지운다(다시 이어졌을 때 저절로 보내지 않게).
    fn stop_app_send(&self, state: &mut State, phone: &str) {
        if let Some((_, requests)) = self.phone_app {
            requests.take(phone);
        }
        if matches!(state.app_sends.get(phone), Some(AppSend::Sending { .. })) {
            state
                .app_sends
                .insert(phone.to_owned(), AppSend::Failed("연결이 끊김".to_owned()));
        }
    }

    fn app_send_json(state: &State, id: Option<&str>) -> String {
        match id.and_then(|id| state.app_sends.get(id)) {
            None => "null".to_owned(),
            Some(AppSend::Sending { sent, total }) => {
                let percent = if *total == 0 { 0 } else { sent * 100 / total };
                json::object(&[
                    ("step", json::text("sending")),
                    ("percent", percent.to_string()),
                ])
            }
            Some(AppSend::Done) => json::object(&[("step", json::text("done"))]),
            Some(AppSend::Failed(reason)) => json::object(&[
                ("step", json::text("failed")),
                ("reason", json::text(reason)),
            ]),
        }
    }

    /// 앱 설치는 오래 걸리므로 따로 스레드에서. adb 로 들어온 기기만, 한 기기에 하나씩.
    fn start_install(&'static self, serial: String) {
        let Some(install) = self.install else { return };
        {
            let mut state = self.lock();
            let android = state
                .origin
                .get(&serial)
                .is_some_and(|source| source.name == "adb");
            if !android || !state.installing.insert(serial.clone()) {
                return;
            }
        }
        std::thread::spawn(move || {
            let result = install.install(&serial);
            let installed = result.is_ok();
            {
                let mut state = self.lock();
                state.installing.remove(&serial);
                if result.is_ok() {
                    state.apps.insert(serial.clone(), true);
                }
                state.notice = Some(match result {
                    Ok(()) => Notice {
                        text: "폰에 SideDesk 앱을 깔았습니다. 이어서 등록합니다".to_owned(),
                        good: true,
                    },
                    Err(error) => Notice {
                        text: error.0,
                        good: false,
                    },
                });
            }
            // 막 깐 앱은 새 키를 가지므로 바로 등록을 이어 간다(앱은 설치 뒤 열려 있다).
            if installed {
                self.start_pairing(&serial);
            }
            self.publish();
        });
    }

    /// 상태가 바뀔 때마다 화면에 보낼 JSON 을 받는다.
    pub fn on_change(&self, send: impl Fn(String) + Send + 'static) {
        *self.changed.lock().unwrap_or_else(|lock| lock.into_inner()) = Some(Box::new(send));
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|lock| lock.into_inner())
    }

    /// 화면에서 온 명령
    pub fn command(&'static self, body: &str) {
        let Some((name, value)) = json::command(body) else {
            return;
        };
        match name.as_str() {
            "ready" => {}
            "pair" => self.start_pairing(&value),
            "answer" => {
                let mut state = self.lock();
                let same = value == "true";
                if let Some(pairing) = &mut state.pairing
                    && let Some(reply) = pairing.reply.take()
                {
                    let _ = reply.send(same);
                }
                if !same {
                    state.pairing = None;
                }
            }
            "forget" => {
                if let Some(key) = decode(&value)
                    && let Err(error) = self.keys.forget(key)
                {
                    self.lock().notice = Some(Notice {
                        text: error.0,
                        good: false,
                    });
                }
            }
            "install" => self.start_install(value),
            "send-app" => {
                if let Some((_, requests)) = self.phone_app {
                    let mut state = self.lock();
                    if self.app_behind(&state, &value) {
                        requests.ask(&value);
                        state
                            .app_sends
                            .insert(value, AppSend::Sending { sent: 0, total: 0 });
                    }
                }
            }
            "weather" => self.choose_weather(&value),
            "kma-key" => self.put_key(value),
            "kma-key-clear" => self.clear_key(),
            "update-check" => {
                thread::spawn(move || self.check_update());
                return;
            }
            "update-install" => self.start_update(),
            "update-beta" => {
                let Some(update) = self.update else { return };
                if let Err(error) = update.set_beta(value == "true") {
                    self.lock().notice = Some(Notice {
                        text: error,
                        good: false,
                    });
                } else {
                    // 찾는 범위가 바뀌었으니 다시 확인한다(바꿔 끼우는 중이면 건너뜀).
                    thread::spawn(move || self.check_update());
                }
            }
            "claude-answers" => {
                if let Some(claude) = self.claude
                    && let Err(error) = claude.set(value == "true")
                {
                    self.lock().notice = Some(Notice {
                        text: error,
                        good: false,
                    });
                }
            }
            _ => return,
        }
        self.publish();
    }

    fn choose_weather(&self, value: &str) {
        let Some(setup) = self.weather.filter(|setup| setup.supported()) else {
            return;
        };
        let choice = match value {
            "kma" => Choice::Kma,
            _ => Choice::OpenMeteo,
        };
        if let Err(error) = setup.set_choice(choice) {
            self.lock().key_result = Some(Notice {
                text: error.0,
                good: false,
            });
        }
    }

    /// 키는 받은 그대로 다른 곳에 남기지 않는다. 확인은 따로 스레드에서 한다.
    fn put_key(&'static self, value: String) {
        let key = Secret::new(value);
        let Some(setup) = self.weather.filter(|setup| setup.supported()) else {
            return;
        };
        let shape = key
            .expose()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=%".contains(&b));
        let round = {
            let mut state = self.lock();
            state.key_round += 1;
            if key.expose().is_empty() || !shape {
                state.checking = false;
                state.key_result = Some(Notice {
                    text: "인증키 모양이 아닙니다".to_owned(),
                    good: false,
                });
                return;
            }
            state.checking = true;
            state.key_result = None;
            state.key_round
        };
        thread::spawn(move || {
            let check = setup.check_key(&key);
            let saved = {
                let _io = self.key_io.lock().unwrap_or_else(|lock| lock.into_inner());
                // 지우기나 새 넣기는 번호를 먼저 올리므로, 여기서 번호가 같으면 이 저장이 마지막이다.
                if self.lock().key_round != round {
                    return;
                }
                match check {
                    KeyCheck::Good | KeyCheck::Limit => setup.save_key(&key).map(|_| true),
                    _ => Ok(false),
                }
            };
            let mut state = self.lock();
            if state.key_round != round {
                return;
            }
            let (text, good) = match (check, saved) {
                (_, Err(error)) => (error.0, false),
                (KeyCheck::Good, _) => ("확인했습니다".to_owned(), true),
                (KeyCheck::Limit, _) => (
                    "오늘 호출 한도를 넘었습니다. 키는 저장했습니다".to_owned(),
                    false,
                ),
                (KeyCheck::Wrong, _) => (
                    "인증키가 맞지 않습니다. 새로 받은 키는 한두 시간 뒤부터 쓸 수 있습니다"
                        .to_owned(),
                    false,
                ),
                (KeyCheck::Offline, _) => (
                    "기상청에 연결하지 못했습니다. 잠시 뒤 다시 넣어 주세요".to_owned(),
                    false,
                ),
                (KeyCheck::Unknown, _) => ("인증키를 확인하지 못했습니다".to_owned(), false),
            };
            state.checking = false;
            state.key_result = Some(Notice { text, good });
            drop(state);
            self.publish();
        });
    }

    /// 번호를 먼저 올려 늦게 끝난 확인이 저장하지 못하게 한 뒤 지운다.
    /// 키체인이 물을 수 있어 창 스레드가 아닌 곳에서 지운다.
    fn clear_key(&'static self) {
        let Some(setup) = self.weather.filter(|setup| setup.supported()) else {
            return;
        };
        let round = {
            let mut state = self.lock();
            state.key_round += 1;
            state.checking = false;
            state.key_result = None;
            state.key_round
        };
        thread::spawn(move || {
            let result = {
                let _io = self.key_io.lock().unwrap_or_else(|lock| lock.into_inner());
                setup.clear_key()
            };
            let mut state = self.lock();
            if state.key_round == round {
                state.key_result = result.err().map(|error| Notice {
                    text: error.0,
                    good: false,
                });
            }
            drop(state);
            self.publish();
        });
    }

    fn weather_json(&self, state: &State) -> String {
        let Some(setup) = self.weather.filter(|setup| setup.supported()) else {
            return json::object(&[("supported", "false".into())]);
        };
        let choice = match setup.choice() {
            Choice::Kma => "kma",
            Choice::OpenMeteo => "open-meteo",
        };
        let result = state.key_result.as_ref().map_or_else(
            || "null".to_owned(),
            |notice| {
                json::object(&[
                    ("text", json::text(&notice.text)),
                    ("good", notice.good.to_string()),
                ])
            },
        );
        json::object(&[
            ("supported", "true".into()),
            ("choice", json::text(choice)),
            ("has_key", setup.has_key().to_string()),
            (
                "key_hint",
                setup
                    .key_hint()
                    .map_or_else(|| "null".to_owned(), |hint| json::text(&hint)),
            ),
            ("checking", state.checking.to_string()),
            ("result", result),
        ])
    }

    fn start_pairing(&'static self, id: &str) {
        let round = {
            let mut state = self.lock();
            // 등록은 지금 보이는 기기(USB, 블루투스)에만 한다.
            if state.pairing.is_some() || !state.attached.iter().any(|phone| phone.id == id) {
                return;
            }
            state.rounds += 1;
            let round = state.rounds;
            state.notice = None;
            state.pairing = Some(Pairing {
                round,
                id: id.to_owned(),
                code: None,
                reply: None,
            });
            round
        };
        self.requests.ask(id);
        // 앱이 끝내 안 열리면 상자를 닫는다.
        let wait = self.code_wait;
        thread::spawn(move || {
            thread::sleep(wait);
            let expired = {
                let mut state = self.lock();
                let expired = state
                    .pairing
                    .as_ref()
                    .is_some_and(|p| p.round == round && p.code.is_none());
                if expired {
                    let id = state.pairing.take().map(|p| p.id).unwrap_or_default();
                    self.requests.take(&id);
                    state.notice = Some(Notice {
                        text: "등록하지 못함: 기기에서 SideDesk 앱이 열리지 않음".to_owned(),
                        good: false,
                    });
                }
                expired
            };
            if expired {
                self.publish();
            }
        });
    }

    fn publish(&self) {
        let snapshot = self.snapshot();
        if let Some(send) = self
            .changed
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .as_ref()
        {
            send(snapshot);
        }
    }

    /// 화면 전체 상태를 JSON 으로
    pub fn snapshot(&self) -> String {
        let (trusted, trust_error) = match self.keys.trusted() {
            Ok(trusted) => (trusted, None),
            Err(error) => (Vec::new(), Some(error.0)),
        };
        let devices = self.keys.devices().unwrap_or_default();
        let state = self.lock();
        let paired = trusted.iter().map(|paired| {
            // 붙었던 기록이 없으면 저장한 일련번호(USB)나 알림 신호 지문(블루투스)으로 찾는다.
            let mark = beacon(&paired.key);
            let id = state
                .seen
                .get(&paired.key)
                .filter(|id| state.attached.iter().any(|phone| &phone.id == *id))
                .or_else(|| {
                    state
                        .attached
                        .iter()
                        .find(|phone| match phone.link {
                            Link::Usb => !paired.serial.is_empty() && phone.id == paired.serial,
                            Link::Ble => phone.beacon == Some(mark),
                        })
                        .map(|phone| &phone.id)
                })
                .or_else(|| state.seen.get(&paired.key));
            let plugged = id.and_then(|id| state.attached.iter().find(|phone| phone.id == *id));
            // 이름 없이 저장된 기기는 꽂혀 있는 동안 adb 가 알려 준 모델명을 쓴다.
            let name = match (paired.name.as_str(), plugged) {
                ("", Some(phone)) => phone.model.as_deref().unwrap_or(""),
                (name, _) => name,
            };
            let (status, reason) = match id.and_then(|id| state.status.get(id)) {
                Some(Status::Connected { key }) if *key == paired.key => ("connected", None),
                Some(Status::Lost(reason)) => ("lost", Some(reason.as_str())),
                Some(Status::Refused(reason)) => ("refused", Some(reason.as_str())),
                _ if plugged.is_some() => ("waiting", None),
                _ => ("idle", None),
            };
            // USB 든 블루투스든 폰 앱이 알린 기기 고유값을 보인다. 옛 앱이라 모르면 비워 둔다.
            let serial = devices
                .iter()
                .find(|(key, _)| *key == paired.key)
                .map(|(_, device)| device.as_str());
            let link = plugged.map(|phone| phone.link.to_string());
            let android = plugged
                .filter(|phone| Self::is_android(&state, &phone.id))
                .map(|phone| phone.id.as_str());
            json::object(&[
                ("key", json::text(&encode(&paired.key))),
                ("android", json::optional(android)),
                ("app", Self::app_json(&state, android)),
                (
                    "installing",
                    android
                        .is_some_and(|id| state.installing.contains(id))
                        .to_string(),
                ),
                ("fingerprint", json::text(&fingerprint(&paired.key))),
                ("name", json::text(name)),
                ("link", json::optional(link.as_deref())),
                ("serial", json::optional(serial)),
                ("status", json::text(status)),
                ("reason", json::optional(reason)),
                (
                    "appVersion",
                    json::optional(
                        id.and_then(|id| state.app_versions.get(id))
                            .and_then(|v| v.as_deref()),
                    ),
                ),
                (
                    "appUpdate",
                    (status == "connected" && id.is_some_and(|id| self.app_behind(&state, id)))
                        .to_string(),
                ),
                (
                    "appSend",
                    Self::app_send_json(&state, id.map(String::as_str)),
                ),
                ("phoneId", json::optional(id.map(String::as_str))),
            ])
        });
        // 등록된 블루투스 기기는 위 등록 줄에 보이고, 여기에는 등록 안 된 블루투스 기기만 더한다.
        // 등록 안 된 폰이 USB 로도 꽂혀 있으면(USB 로 알린 키가 같으면) USB 줄 하나만 보인다.
        let marks: Vec<_> = trusted
            .iter()
            .map(|paired| beacon(&paired.key))
            .chain(
                state
                    .attached
                    .iter()
                    .filter(|phone| phone.link == Link::Usb)
                    .filter_map(|phone| state.strangers.get(&phone.id))
                    .map(beacon),
            )
            .collect();
        let attached = state
            .attached
            .iter()
            .filter(|phone| {
                phone.link == Link::Usb || phone.beacon.is_some_and(|mark| !marks.contains(&mark))
            })
            .map(|phone| {
                let (status, reason) = match (&phone.blocked, state.status.get(&phone.id)) {
                    (Some(reason), _) => ("blocked", Some(reason.as_str())),
                    (None, Some(Status::Connected { .. })) => ("connected", None),
                    (None, Some(Status::Refused(reason))) => ("refused", Some(reason.as_str())),
                    (None, Some(Status::Lost(reason))) => ("waiting", Some(reason.as_str())),
                    (None, None) => ("waiting", None),
                };
                let status = if state.pairing.as_ref().is_some_and(|p| p.id == phone.id) {
                    "pairing"
                } else {
                    status
                };
                // 이 기기로 붙었던 키나 이 일련번호가 등록 목록에 있으면 등록된 기기다.
                // 일련번호만 맞고 거절됐다면(앱을 다시 깔아 키가 바뀜) 다시 등록할 수 있게 둔다.
                let refused = matches!(state.status.get(&phone.id), Some(Status::Refused(_)));
                let paired = state.seen.iter().any(|(key, id)| {
                    *id == phone.id && trusted.iter().any(|paired| paired.key == *key)
                }) || (!refused
                    && trusted.iter().any(|paired| paired.serial == phone.id));
                let android = Self::is_android(&state, &phone.id);
                json::object(&[
                    ("id", json::text(&phone.id)),
                    ("android", android.to_string()),
                    (
                        "app",
                        Self::app_json(&state, android.then_some(phone.id.as_str())),
                    ),
                    (
                        "installing",
                        state.installing.contains(&phone.id).to_string(),
                    ),
                    // 블루투스 id 는 읽을 수 없는 긴 주소라, 이름을 모르면 대신 보일 말을 쓴다.
                    (
                        "name",
                        json::text(phone.model.as_deref().unwrap_or(match phone.link {
                            Link::Usb => &phone.id,
                            Link::Ble => "이름 모르는 폰",
                        })),
                    ),
                    ("status", json::text(status)),
                    ("reason", json::optional(reason)),
                    ("paired", paired.to_string()),
                    ("link", json::text(&phone.link.to_string())),
                ])
            });
        let pairing = state.pairing.as_ref().map_or_else(
            || "null".to_owned(),
            |pairing| {
                let phone = state.attached.iter().find(|phone| phone.id == pairing.id);
                let name = match phone {
                    Some(Phone {
                        model: Some(model), ..
                    }) => model.clone(),
                    Some(Phone {
                        link: Link::Ble, ..
                    }) => "이름 모르는 폰".to_owned(),
                    _ => pairing.id.clone(),
                };
                json::object(&[
                    ("id", json::text(&pairing.id)),
                    ("name", json::text(&name)),
                    ("code", json::optional(pairing.code.as_deref())),
                    (
                        "waiting",
                        (pairing.code.is_some() && pairing.reply.is_none()).to_string(),
                    ),
                ])
            },
        );
        let notice = match (&trust_error, &state.notice) {
            (Some(error), _) => {
                json::object(&[("text", json::text(error)), ("good", "false".into())])
            }
            (None, Some(notice)) => json::object(&[
                ("text", json::text(&notice.text)),
                ("good", notice.good.to_string()),
            ]),
            (None, None) => "null".to_owned(),
        };
        json::object(&[
            (
                "computer",
                json::object(&[
                    ("name", json::text(&self.computer.name)),
                    ("version", json::text(&self.computer.version)),
                    ("fingerprint", json::text(&fingerprint(&self.computer.key))),
                ]),
            ),
            ("paired", json::array(paired)),
            ("attached", json::array(attached)),
            ("pairing", pairing),
            ("notice", notice),
            ("weather", self.weather_json(&state)),
            ("problems", json::array(Self::problems(&state))),
            ("canInstall", self.install.is_some().to_string()),
            (
                "claudeAnswers",
                match self.claude {
                    Some(claude) => claude.on().to_string(),
                    None => "null".to_owned(),
                },
            ),
            ("update", self.update_json(&state)),
        ])
    }

    /// adb 기기의 폰 앱 설치 여부를 다시 읽는다(상태 잠금 밖에서 adb 에 묻는다).
    fn check_apps(&self, ids: Vec<String>) {
        let Some(install) = self.install else { return };
        for id in ids {
            let found = install.has_app(&id);
            let mut state = self.lock();
            match found {
                Some(found) if state.origin.contains_key(&id) => {
                    state.apps.insert(id, found);
                }
                _ => {
                    state.apps.remove(&id);
                }
            }
        }
    }

    fn app_json(state: &State, id: Option<&str>) -> String {
        id.and_then(|id| state.apps.get(id))
            .map_or_else(|| "null".to_owned(), bool::to_string)
    }

    fn is_android(state: &State, id: &str) -> bool {
        state
            .origin
            .get(id)
            .is_some_and(|source| source.name == "adb")
    }

    /// 보일 문제 문장. 같은 길의 다른 출처가 살아 있으면 그 길의 문제는 숨긴다
    /// (아이폰만 쓰는 맥에서 adb 가 없다는 문장이 늘 남지 않게).
    fn problems(state: &State) -> impl Iterator<Item = String> + '_ {
        let mut sources: Vec<&Source> = state.problems.keys().collect();
        sources.sort();
        sources
            .into_iter()
            .filter(|source| {
                !state
                    .healthy
                    .iter()
                    .any(|other| other.link == source.link && other != *source)
            })
            .map(|source| json::text(&state.problems[source]))
    }

    /// 짝 맺기 중인 폰이 끝났으면 상자를 닫고 이유를 남긴다.
    fn end_pairing(state: &mut State, id: &str, notice: Option<Notice>) {
        if state
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.id == id)
        {
            state.pairing = None;
            state.notice = notice;
        }
    }

    /// 숫자가 뜬 뒤에 끝난 짝 맺기만 실패로 닫는다. 숫자 전에는 앱이 열리길 기다리는 중이다.
    fn fail_pairing(state: &mut State, id: &str, reason: &str) {
        if state
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.id == id && pairing.code.is_some())
        {
            Self::end_pairing(
                state,
                id,
                Some(Notice {
                    text: format!("등록하지 못함: {reason}"),
                    good: false,
                }),
            );
        }
    }
}

impl Report for Board {
    fn note(&self, phone: &str, note: Note) {
        let mut recheck = Vec::new();
        {
            let mut state = self.lock();
            match note {
                Note::Connected { key } => {
                    state.apps.insert(phone.to_owned(), true);
                    state.seen.insert(key, phone.to_owned());
                    state
                        .status
                        .insert(phone.to_owned(), Status::Connected { key });
                }
                Note::Paired { key } => {
                    state.strangers.remove(phone);
                    state.seen.insert(key, phone.to_owned());
                    Self::end_pairing(
                        &mut state,
                        phone,
                        Some(Notice {
                            text: "등록했습니다".to_owned(),
                            good: true,
                        }),
                    );
                }
                Note::Lost(reason) => {
                    Self::fail_pairing(&mut state, phone, &reason);
                    self.stop_app_send(&mut state, phone);
                    state.status.insert(phone.to_owned(), Status::Lost(reason));
                    // 앱을 지웠거나 껐을 수 있으니 다시 본다.
                    if Self::is_android(&state, phone) {
                        recheck.push(phone.to_owned());
                    }
                }
                Note::Stranger { key } => {
                    state.strangers.insert(phone.to_owned(), key);
                }
                Note::PhoneApp { version } => {
                    state.app_versions.insert(phone.to_owned(), version);
                }
                Note::AppProgress { sent, total } => {
                    state
                        .app_sends
                        .insert(phone.to_owned(), AppSend::Sending { sent, total });
                }
                Note::AppDone(Ok(())) => {
                    state.app_sends.insert(phone.to_owned(), AppSend::Done);
                }
                Note::AppDone(Err(reason)) => {
                    state
                        .app_sends
                        .insert(phone.to_owned(), AppSend::Failed(reason));
                }
                Note::Refused(reason) => {
                    Self::fail_pairing(&mut state, phone, &reason);
                    self.stop_app_send(&mut state, phone);
                    state
                        .status
                        .insert(phone.to_owned(), Status::Refused(reason));
                }
            }
        }
        self.check_apps(recheck);
        self.publish();
    }

    fn link(&self, source: Source, problem: Option<String>) {
        {
            let mut state = self.lock();
            match problem {
                None => {
                    let fixed = state.problems.remove(&source).is_some();
                    let new = state.healthy.insert(source);
                    if !fixed && !new {
                        return;
                    }
                }
                // 출처를 쓸 수 없으면 그 출처의 기기를 알 수 없다. 그 이유로 끊김으로 둔다.
                Some(reason) => {
                    state.healthy.remove(&source);
                    if state.problems.get(&source) == Some(&reason) {
                        return;
                    }
                    let ids = Self::from_source(&state, source);
                    for id in &ids {
                        state
                            .status
                            .insert(id.clone(), Status::Lost(reason.clone()));
                        state.origin.remove(id);
                    }
                    state.attached.retain(|phone| !ids.contains(&phone.id));
                    if let Some(id) = state.pairing.as_ref().map(|pairing| pairing.id.clone())
                        && ids.contains(&id)
                    {
                        self.requests.take(&id);
                        state.pairing = None;
                    }
                    state.problems.insert(source, reason);
                }
            }
        }
        self.publish();
    }

    fn phones(&self, source: Source, phones: &[Phone]) {
        if source.link != Link::Ble {
            return self.apply_phones(source, phones);
        }
        // 블루투스 신호를 잠깐 놓친 기기는 BLE_HOLD 동안 목록에 남긴다. 같은 지문의 새 id 가 보이면 바로 바꾼다.
        let merged = {
            let mut state = self.lock();
            let mut merged = phones.to_vec();
            let now = Instant::now();
            let held: Vec<Phone> = state
                .attached
                .iter()
                .filter(|old| state.origin.get(&old.id) == Some(&source))
                .filter(|old| {
                    !phones.iter().any(|phone| {
                        phone.id == old.id || (phone.beacon.is_some() && phone.beacon == old.beacon)
                    })
                })
                .cloned()
                .collect();
            let mut keep = HashMap::new();
            for old in held {
                let since = state.ble_missing.get(&old.id).copied().unwrap_or(now);
                if now.duration_since(since) < BLE_HOLD {
                    keep.insert(old.id.clone(), since);
                    merged.push(old);
                }
            }
            state.ble_missing = keep;
            merged
        };
        self.apply_phones(source, &merged);
    }
}

impl Board {
    fn apply_phones(&self, source: Source, phones: &[Phone]) {
        let recheck: Vec<String>;
        {
            let mut state = self.lock();
            let link = source.link;
            let mine = Self::from_source(&state, source);
            let gone: Vec<String> = mine
                .iter()
                .filter(|old| !phones.iter().any(|phone| phone.id == **old))
                .cloned()
                .collect();
            let reason = match link {
                Link::Usb => "USB 연결이 끊김",
                Link::Ble => "블루투스 신호가 사라짐",
            };
            for id in gone {
                // 블루투스 id 는 주소가 바뀔 때마다 새로 생기므로, 등록 줄이 가리키지 않는 옛 id 는 지운다.
                let pointed = state.seen.values().any(|seen| *seen == id);
                if link == Link::Ble && !pointed {
                    state.status.remove(&id);
                } else {
                    state.status.insert(id, Status::Lost(reason.to_owned()));
                }
            }
            // 등록 중인 기기가 이 출처의 것이었을 때만 닫는다(다른 출처의 목록은 상관없다).
            if let Some(pairing) = &state.pairing
                && mine.contains(&pairing.id)
                && !phones.iter().any(|phone| phone.id == pairing.id)
            {
                let id = pairing.id.clone();
                self.requests.take(&id);
                Self::end_pairing(
                    &mut state,
                    &id,
                    Some(Notice {
                        text: "등록하지 못함: USB 연결이 끊김".to_owned(),
                        good: false,
                    }),
                );
            }
            state.attached.retain(|phone| !mine.contains(&phone.id));
            for id in &mine {
                state.origin.remove(id);
                if !phones.iter().any(|phone| phone.id == *id) {
                    state.apps.remove(id);
                }
            }
            // 다른 출처가 같은 id 를 냈으면(일어나지 않게 아이폰은 `ios:` 를 붙인다) 새 것으로 바꾼다.
            state
                .attached
                .retain(|old| !phones.iter().any(|phone| phone.id == old.id));
            for phone in phones {
                state.origin.insert(phone.id.clone(), source);
            }
            state.attached.extend_from_slice(phones);
            state.healthy.insert(source);
            // 새로 보인 adb 기기만 폰 앱이 있는지 묻는다.
            recheck = phones
                .iter()
                .filter(|phone| source.name == "adb" && phone.blocked.is_none())
                .filter(|phone| !state.apps.contains_key(&phone.id))
                .map(|phone| phone.id.clone())
                .collect();
        }
        self.check_apps(recheck);
        self.publish();
    }
}

impl Board {
    fn from_source(state: &State, source: Source) -> Vec<String> {
        state
            .attached
            .iter()
            .filter(|phone| state.origin.get(&phone.id) == Some(&source))
            .map(|phone| phone.id.clone())
            .collect()
    }
}

impl Prompt for Board {
    fn ask(&self, phone: &str, code: &str) -> Receiver<bool> {
        let (reply, receiver) = mpsc::channel();
        {
            let mut state = self.lock();
            state.notice = None;
            state.rounds += 1;
            let round = state.rounds;
            state.pairing = Some(Pairing {
                round,
                id: phone.to_owned(),
                code: Some(code.to_owned()),
                reply: Some(reply),
            });
        }
        self.publish();
        receiver
    }
}

fn encode(key: &[u8]) -> String {
    key.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode(text: &str) -> Option<[u8; KEY_LEN]> {
    if text.len() != KEY_LEN * 2 || !text.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..KEY_LEN)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok())
        .collect();
    bytes?.try_into().ok()
}

/// 사람이 비교하기 쉽게 앞 8바이트를 넷씩 끊는다.
fn fingerprint(key: &[u8]) -> String {
    key[..8].chunks(2).map(encode).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use sidedesk_core::Identity;
    use sidedesk_domain::{Paired, PortError};

    use super::*;

    const USB: Source = Source::new(Link::Usb, "adb");
    const MUX: Source = Source::new(Link::Usb, "usbmux");
    const BLE: Source = Source::of(Link::Ble);

    #[derive(Default)]
    struct MemoryKeys(
        StdMutex<Vec<Paired>>,
        StdMutex<Vec<([u8; KEY_LEN], String)>>,
    );

    impl Keys for MemoryKeys {
        fn identity(&self) -> Result<Identity, PortError> {
            Ok(Identity::generate())
        }

        fn trusted(&self) -> Result<Vec<Paired>, PortError> {
            Ok(self.0.lock().unwrap().clone())
        }

        fn trust(&self, key: [u8; KEY_LEN], name: &str, serial: &str) -> Result<(), PortError> {
            self.0.lock().unwrap().push(Paired {
                key,
                name: name.to_owned(),
                serial: serial.to_owned(),
            });
            Ok(())
        }

        fn update(&self, key: [u8; KEY_LEN], name: &str, serial: &str) -> Result<(), PortError> {
            if let Some(saved) = self.0.lock().unwrap().iter_mut().find(|p| p.key == key) {
                saved.name = name.to_owned();
                saved.serial = serial.to_owned();
            }
            Ok(())
        }

        fn forget(&self, key: [u8; KEY_LEN]) -> Result<(), PortError> {
            self.0.lock().unwrap().retain(|paired| paired.key != key);
            Ok(())
        }

        fn remember_device(&self, key: [u8; KEY_LEN], device: &str) -> Result<(), PortError> {
            let mut devices = self.1.lock().unwrap();
            devices.retain(|(saved, _)| *saved != key);
            devices.push((key, device.to_owned()));
            Ok(())
        }

        fn devices(&self) -> Result<Vec<([u8; KEY_LEN], String)>, PortError> {
            Ok(self.1.lock().unwrap().clone())
        }
    }

    fn board_waiting(
        code_wait: Duration,
    ) -> (&'static Board, &'static MemoryKeys, &'static PairRequests) {
        let keys: &'static MemoryKeys = Box::leak(Box::default());
        let requests: &'static PairRequests = Box::leak(Box::default());
        let computer = Computer {
            name: "맥".into(),
            version: "0.1.0".into(),
            key: [7; KEY_LEN],
        };
        let mut board = Board::new(computer, keys, requests);
        board.code_wait = code_wait;
        (Box::leak(Box::new(board)), keys, requests)
    }

    fn board() -> (&'static Board, &'static MemoryKeys, &'static PairRequests) {
        board_waiting(CODE_WAIT)
    }

    fn phone(id: &str) -> Phone {
        Phone::usb(id, Some("SM A716S".into()), None)
    }

    fn air(key: [u8; KEY_LEN]) -> Phone {
        Phone {
            id: "ble:1".into(),
            model: Some("Galaxy A71".into()),
            blocked: None,
            link: Link::Ble,
            beacon: Some(beacon(&key)),
        }
    }

    #[test]
    fn pairing_from_the_window() {
        let (board, keys, requests) = board();
        board.phones(USB, &[phone("a")]);
        board.note("a", Note::Refused("등록되지 않은 상대".into()));
        assert!(board.snapshot().contains(r#""status":"refused""#));

        board.command(r#"{"pair":"a"}"#);
        assert!(requests.is_asked("a"));
        assert!(
            board
                .snapshot()
                .contains(r#""pairing":{"id":"a","name":"SM A716S","code":null"#)
        );

        let reply = board.ask("a", "123456");
        assert!(
            board
                .snapshot()
                .contains(r#""code":"123456","waiting":false"#)
        );
        board.command(r#"{"answer":true}"#);
        assert_eq!(reply.try_recv(), Ok(true));
        assert!(board.snapshot().contains(r#""waiting":true"#));

        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.note("a", Note::Paired { key: [1; KEY_LEN] });
        let snapshot = board.snapshot();
        assert!(snapshot.contains(r#""pairing":null"#), "{snapshot}");
        assert!(snapshot.contains(r#""good":true"#), "{snapshot}");
        // 짝을 맺은 뒤 다시 붙다 끊겨도 실패로 보이지 않는다.
        board.note("a", Note::Lost("끊김".into()));
        assert!(board.snapshot().contains("등록했습니다"));
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        let snapshot = board.snapshot();
        assert!(
            snapshot.contains(r#""name":"SM A716S","status":"connected""#),
            "{snapshot}"
        );
    }

    #[test]
    fn a_failed_pairing_closes_the_box_with_a_reason() {
        let (board, _, _) = board();
        board.phones(USB, &[phone("a")]);
        board.command(r#"{"pair":"a"}"#);
        let _reply = board.ask("a", "123456");
        board.note("a", Note::Refused("등록을 취소함".into()));
        let snapshot = board.snapshot();
        assert!(snapshot.contains(r#""pairing":null"#));
        assert!(snapshot.contains("등록을 취소함"));
    }

    #[test]
    fn the_box_waits_for_the_app_then_gives_up() {
        let (board, _, requests) = board_waiting(Duration::from_millis(100));
        board.phones(USB, &[phone("a")]);
        board.command(r#"{"pair":"a"}"#);
        board.note("a", Note::Lost("기기에서 SideDesk 앱을 열어 주세요".into()));
        board.note("a", Note::Refused("등록되지 않은 상대".into()));
        assert!(
            board.snapshot().contains(r#""pairing":{"#),
            "숫자 전에는 닫지 않는다"
        );
        // 100ms 뒤 닫힌다. 느린 CI 서버를 생각해 고정 시간 대신 기다린다.
        wait_until(|| board.snapshot().contains(r#""pairing":null"#));
        let snapshot = board.snapshot();
        assert!(snapshot.contains("앱이 열리지 않음"));
        assert!(!requests.is_asked("a"));
    }

    struct NewerApp;

    impl PhoneApp for NewerApp {
        fn version(&self) -> Option<String> {
            Some("0.2.0".into())
        }

        fn file(
            &self,
        ) -> Result<std::sync::Arc<sidedesk_domain::AppFile>, sidedesk_domain::PortError> {
            Err(sidedesk_domain::PortError::new("시험에서는 쓰지 않음"))
        }
    }

    #[test]
    fn offers_a_phone_app_update_and_shows_progress() {
        let keys: &'static MemoryKeys = Box::leak(Box::default());
        let requests: &'static PairRequests = Box::leak(Box::default());
        let sends: &'static PairRequests = Box::leak(Box::default());
        let computer = Computer {
            name: "맥".into(),
            version: "0.1.0".into(),
            key: [7; KEY_LEN],
        };
        let board: &'static Board = Box::leak(Box::new(
            Board::new(computer, keys, requests).with_phone_app(&NewerApp, sends),
        ));
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(USB, &[phone("a")]);
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        board.note("a", Note::PhoneApp { version: None });
        assert!(
            board.snapshot().contains(r#""appUpdate":false"#),
            "버전을 모르는 옛 앱에는 보내지 않음"
        );
        board.note(
            "a",
            Note::PhoneApp {
                version: Some("0.1.0".into()),
            },
        );
        assert!(
            board
                .snapshot()
                .contains(r#""appVersion":"0.1.0","appUpdate":true"#)
        );
        board.command(r#"{"send-app":"a"}"#);
        assert!(sends.is_asked("a"));
        board.note(
            "a",
            Note::AppProgress {
                sent: 50,
                total: 200,
            },
        );
        assert!(
            board
                .snapshot()
                .contains(r#""step":"sending","percent":25"#)
        );
        board.note("a", Note::Lost("끊김".into()));
        assert!(
            board
                .snapshot()
                .contains(r#""step":"failed","reason":"연결이 끊김""#),
            "끊기면 보내는 중을 실패로"
        );
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        board.note(
            "a",
            Note::AppDone(Err("받은 폰 앱이 보낸 것과 다릅니다".into())),
        );
        assert!(
            board
                .snapshot()
                .contains(r#""step":"failed","reason":"받은 폰 앱이 보낸 것과 다릅니다""#)
        );
        board.note(
            "a",
            Note::PhoneApp {
                version: Some("0.2.0".into()),
            },
        );
        assert!(
            board.snapshot().contains(r#""appUpdate":false"#),
            "새 판이 되면 단추를 내림"
        );
    }

    #[test]
    fn unplugging_turns_the_phone_red_and_ends_pairing() {
        let (board, keys, requests) = board();
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(USB, &[phone("a"), phone("b")]);
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        board.command(r#"{"pair":"b"}"#);
        board.phones(USB, &[]);
        let snapshot = board.snapshot();
        assert!(
            snapshot.contains(r#""status":"lost","reason":"USB 연결이 끊김""#),
            "{snapshot}"
        );
        assert!(snapshot.contains(r#""pairing":null"#));
        assert!(!requests.is_asked("b"));
    }

    #[test]
    fn a_paired_phone_offers_no_pairing_while_disconnected() {
        let (board, keys, _) = board();
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(USB, &[phone("a")]);
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        board.note("a", Note::Lost("기기에서 SideDesk 앱을 열어 주세요".into()));
        assert!(board.snapshot().contains(r#""paired":true"#));
    }

    #[test]
    fn saying_no_closes_the_box_and_only_one_pairing_at_a_time() {
        let (board, _, requests) = board();
        board.phones(USB, &[phone("a"), phone("b")]);
        board.command(r#"{"pair":"a"}"#);
        board.command(r#"{"pair":"b"}"#);
        assert!(!requests.is_asked("b"));
        let reply = board.ask("a", "123456");
        board.command(r#"{"answer":false}"#);
        assert_eq!(reply.try_recv(), Ok(false));
        assert!(board.snapshot().contains(r#""pairing":null"#));
    }

    #[test]
    fn losing_adb_shows_its_reason_on_every_phone() {
        let (board, keys, _) = board();
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(USB, &[phone("a")]);
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        board.link(USB, Some("adb 서버에 접속하지 못함".into()));
        let snapshot = board.snapshot();
        assert!(
            snapshot.contains(r#""status":"lost","reason":"adb 서버에 접속하지 못함""#),
            "{snapshot}"
        );
        assert!(snapshot.contains(r#""attached":[]"#));
        assert!(snapshot.contains(r#""problems":["adb 서버에 접속하지 못함"]"#));
        board.link(USB, None);
        assert!(board.snapshot().contains(r#""problems":[]"#));
    }

    #[test]
    fn a_registered_phone_shows_bluetooth_and_a_stranger_can_be_registered() {
        let (board, keys, _) = board();
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(
            BLE,
            &[
                air([1; KEY_LEN]),
                Phone {
                    id: "ble:2".into(),
                    ..air([9; KEY_LEN])
                },
            ],
        );
        let snapshot = board.snapshot();
        assert!(snapshot.contains(r#""link":"블루투스""#), "{snapshot}");
        assert!(
            snapshot.contains(r#""serial":null"#),
            "폰이 고유값을 알리기 전에는 비워 둠(adb 일련번호를 보이지 않음)"
        );
        keys.remember_device([1; KEY_LEN], "9774d56d682e549c")
            .unwrap();
        assert!(
            board.snapshot().contains(r#""serial":"9774d56d682e549c""#),
            "USB 든 블루투스든 폰이 알린 고유값을 보임"
        );
        let snapshot = board.snapshot();
        let attached = snapshot.split(r#""attached":"#).nth(1).unwrap();
        assert!(
            attached.contains(r#""id":"ble:2""#),
            "등록 안 된 블루투스 기기는 등록할 수 있게 보임"
        );
        assert!(
            !attached.contains(r#""id":"ble:1""#),
            "등록된 기기는 위 등록 줄에만"
        );
    }

    #[test]
    fn an_unregistered_phone_on_usb_and_bluetooth_shows_once() {
        let (board, _, _) = board();
        board.phones(USB, &[phone("a")]);
        board.phones(BLE, &[air([9; KEY_LEN])]);
        assert!(
            board.snapshot().contains(r#""id":"ble:1""#),
            "키를 모르면 따로 보임"
        );
        board.note("a", Note::Stranger { key: [9; KEY_LEN] });
        let snapshot = board.snapshot();
        assert!(
            !snapshot.contains(r#""id":"ble:1""#),
            "같은 키면 블루투스 줄을 숨김: {snapshot}"
        );
        assert!(snapshot.contains(r#""id":"a""#));
        board.phones(USB, &[]);
        assert!(
            board.snapshot().contains(r#""id":"ble:1""#),
            "케이블을 뽑으면 블루투스 줄이 다시 보임"
        );
    }

    #[test]
    fn a_bluetooth_phone_missed_for_a_moment_does_not_blink() {
        let (board, _, _) = board();
        board.phones(BLE, &[air([9; KEY_LEN])]);
        board.phones(BLE, &[]);
        assert!(
            board.snapshot().contains(r#""id":"ble:1""#),
            "잠깐 놓쳐도 줄이 남음"
        );
        board.phones(
            BLE,
            &[Phone {
                id: "ble:2".into(),
                ..air([9; KEY_LEN])
            }],
        );
        let snapshot = board.snapshot();
        assert!(
            !snapshot.contains(r#""id":"ble:1""#),
            "같은 지문의 새 id 로 바뀜: {snapshot}"
        );
        assert!(snapshot.contains(r#""id":"ble:2""#));
    }

    #[test]
    fn pairing_over_bluetooth_from_the_window() {
        let (board, _, requests) = board();
        board.phones(BLE, &[air([9; KEY_LEN])]);
        board.command(r#"{"pair":"ble:1"}"#);
        assert!(
            requests.is_asked("ble:1"),
            "블루투스 기기도 창에서 등록을 시작함"
        );
        assert!(board.snapshot().contains(r#""status":"pairing""#));
    }

    #[test]
    fn bluetooth_list_does_not_wipe_usb() {
        let (board, keys, _) = board();
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(USB, &[phone("a")]);
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        board.phones(BLE, &[]);
        board.link(BLE, Some("맥의 블루투스가 꺼져 있습니다".into()));
        let snapshot = board.snapshot();
        assert!(snapshot.contains(r#""link":"USB""#), "{snapshot}");
        assert!(snapshot.contains(r#""status":"connected""#), "{snapshot}");
    }

    #[test]
    fn a_late_bluetooth_drop_does_not_cover_usb() {
        let (board, keys, _) = board();
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(USB, &[phone("a")]);
        board.phones(BLE, &[air([1; KEY_LEN])]);
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        // 물러난 블루투스는 알리지 않으므로, 끊김이 와도 다른 id 에 붙는다.
        board.note("ble:1", Note::Lost("끊김".into()));
        assert!(board.snapshot().contains(r#""status":"connected""#));
    }

    fn iphone() -> Phone {
        Phone::usb("ios:00008110", Some("iPhone".into()), None)
    }

    #[test]
    fn missing_adb_leaves_a_connected_iphone_alone_and_hides_its_reason() {
        let (board, keys, _) = board();
        keys.trust([2; KEY_LEN], "iPhone", "ios:00008110").unwrap();
        board.link(MUX, None);
        board.phones(MUX, &[iphone()]);
        board.note("ios:00008110", Note::Connected { key: [2; KEY_LEN] });
        // adb 는 1초마다 같은 이유로 끝난다.
        for _ in 0..3 {
            board.link(USB, Some("adb 서버에 접속하지 못함".into()));
        }
        let snapshot = board.snapshot();
        assert!(snapshot.contains(r#""status":"connected""#), "{snapshot}");
        assert!(snapshot.contains("ios:00008110"), "{snapshot}");
        assert!(snapshot.contains(r#""problems":[]"#), "{snapshot}");
        // usbmux 마저 안 되면 두 이유가 다 보인다.
        board.link(MUX, Some("usbmuxd 에 접속하지 못함".into()));
        let snapshot = board.snapshot();
        assert!(
            snapshot
                .contains(r#""problems":["adb 서버에 접속하지 못함","usbmuxd 에 접속하지 못함"]"#),
            "{snapshot}"
        );
    }

    struct Installs(Mutex<Vec<String>>);

    impl AppInstall for Installs {
        fn install(&self, serial: &str) -> Result<(), PortError> {
            self.0.lock().unwrap().push(serial.to_owned());
            Ok(())
        }

        fn has_app(&self, serial: &str) -> Option<bool> {
            Some(serial != "bare")
        }
    }

    #[test]
    fn installs_the_app_only_on_android_phones() {
        let installs: &'static Installs = Box::leak(Box::new(Installs(Mutex::default())));
        let keys: &'static MemoryKeys = Box::leak(Box::default());
        let requests: &'static PairRequests = Box::leak(Box::default());
        let computer = Computer {
            name: "맥".into(),
            version: "0.1.0".into(),
            key: [7; KEY_LEN],
        };
        let board: &'static Board = Box::leak(Box::new(
            Board::new(computer, keys, requests).with_install(installs),
        ));
        board.phones(USB, &[phone("a"), phone("bare")]);
        board.phones(MUX, &[iphone()]);
        let snapshot = board.snapshot();
        assert!(snapshot.contains(r#""canInstall":true"#), "{snapshot}");
        assert!(
            snapshot.contains(r#""id":"bare","android":true,"app":false"#),
            "{snapshot}"
        );
        assert!(
            snapshot.contains(r#""id":"a","android":true,"app":true"#),
            "{snapshot}"
        );
        assert!(
            snapshot.contains(r#""id":"a","android":true"#),
            "{snapshot}"
        );
        board.command(r#"{"install":"ios:00008110"}"#);
        board.command(r#"{"install":"a"}"#);
        for _ in 0..100 {
            if board.snapshot().contains(r#""pairing":{"id":"a""#) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*installs.0.lock().unwrap(), ["a"]);
        // 설치가 끝나면 등록이 바로 시작된다.
        assert!(
            board.snapshot().contains(r#""pairing":{"id":"a""#),
            "{}",
            board.snapshot()
        );
    }

    #[test]
    fn no_installer_hides_the_button() {
        let (board, _, _) = board();
        board.phones(USB, &[phone("a")]);
        assert!(board.snapshot().contains(r#""canInstall":false"#));
    }

    #[test]
    fn one_usb_source_list_does_not_drop_the_other() {
        let (board, keys, _) = board();
        keys.trust([1; KEY_LEN], "SM A716S", "a").unwrap();
        board.phones(USB, &[phone("a")]);
        board.note("a", Note::Connected { key: [1; KEY_LEN] });
        board.phones(MUX, &[iphone()]);
        board.phones(MUX, &[]);
        let snapshot = board.snapshot();
        assert!(snapshot.contains(r#""status":"connected""#), "{snapshot}");
        assert!(snapshot.contains(r#""id":"a""#), "{snapshot}");
        assert!(!snapshot.contains(r#""id":"ios:00008110""#), "{snapshot}");
    }

    #[test]
    fn another_source_list_does_not_close_the_pairing_box() {
        let (board, _, requests) = board();
        board.phones(USB, &[phone("a")]);
        board.command(r#"{"pair":"a"}"#);
        board.phones(BLE, &[]);
        board.phones(MUX, &[]);
        assert!(board.snapshot().contains(r#""pairing":{"id":"a""#));
        assert!(requests.is_asked("a"));
    }

    #[test]
    fn forgetting_from_the_window() {
        let (board, keys, _) = board();
        keys.trust([1; KEY_LEN], "A", "a").unwrap();
        board.command(&format!(r#"{{"forget":"{}"}}"#, encode(&[1; KEY_LEN])));
        assert!(keys.trusted().unwrap().is_empty());
    }

    /// 키 확인을 손으로 풀어 주는 가짜 설정. 받은 키는 저장한 것만 남긴다.
    struct Setup {
        choice: Mutex<Choice>,
        saved: Mutex<Option<String>>,
        answer: Mutex<Option<std::sync::mpsc::Receiver<KeyCheck>>>,
        checks: Mutex<Vec<String>>,
    }

    impl WeatherSetup for Setup {
        fn supported(&self) -> bool {
            true
        }
        fn choice(&self) -> Choice {
            *self.choice.lock().unwrap()
        }
        fn set_choice(&self, choice: Choice) -> Result<(), PortError> {
            *self.choice.lock().unwrap() = choice;
            Ok(())
        }
        fn has_key(&self) -> bool {
            self.saved.lock().unwrap().is_some()
        }
        fn check_key(&self, key: &Secret) -> KeyCheck {
            self.checks.lock().unwrap().push(key.expose().to_owned());
            let answer = self.answer.lock().unwrap().take();
            answer.map_or(KeyCheck::Good, |answer| answer.recv().unwrap())
        }
        fn save_key(&self, key: &Secret) -> Result<(), PortError> {
            *self.saved.lock().unwrap() = Some(key.expose().to_owned());
            Ok(())
        }
        fn clear_key(&self) -> Result<(), PortError> {
            *self.saved.lock().unwrap() = None;
            Ok(())
        }
    }

    fn weather_board() -> (&'static Board, &'static Setup) {
        let setup: &'static Setup = Box::leak(Box::new(Setup {
            choice: Mutex::default(),
            saved: Mutex::default(),
            answer: Mutex::default(),
            checks: Mutex::default(),
        }));
        let keys: &'static MemoryKeys = Box::leak(Box::default());
        let requests: &'static PairRequests = Box::leak(Box::default());
        let computer = Computer {
            name: "맥".into(),
            version: "0.1.0".into(),
            key: [7; KEY_LEN],
        };
        let board = Board::new(computer, keys, requests).with_weather(setup);
        (Box::leak(Box::new(board)), setup)
    }

    fn settle(board: &Board) -> String {
        for _ in 0..4000 {
            let snapshot = board.snapshot();
            if snapshot.contains(r#""checking":false"#) {
                return snapshot;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("확인이 끝나지 않음");
    }

    #[test]
    fn choosing_the_weather_provider() {
        let (board, setup) = weather_board();
        assert!(board.snapshot().contains(r#""choice":"open-meteo""#));
        board.command(r#"{"weather":"kma"}"#);
        assert_eq!(*setup.choice.lock().unwrap(), Choice::Kma);
        assert!(
            board
                .snapshot()
                .contains(r#""choice":"kma","has_key":false"#)
        );
    }

    #[test]
    fn a_good_key_is_saved_and_never_shown() {
        let (board, setup) = weather_board();
        board.command(r#"{"kma-key":"Abc%2B123=="}"#);
        let snapshot = settle(board);
        assert_eq!(setup.saved.lock().unwrap().as_deref(), Some("Abc%2B123=="));
        assert!(snapshot.contains(r#""has_key":true"#), "{snapshot}");
        assert!(snapshot.contains("확인했습니다"));
        assert!(!snapshot.contains("Abc"));
        board.command(r#"{"kma-key-clear":""}"#);
        wait_until(|| setup.saved.lock().unwrap().is_none());
        assert!(board.snapshot().contains(r#""has_key":false"#));
    }

    #[test]
    fn wrong_or_odd_keys_are_not_saved() {
        let (board, setup) = weather_board();
        let (tell, answer) = mpsc::channel();
        *setup.answer.lock().unwrap() = Some(answer);
        board.command(r#"{"kma-key":"wrongkey"}"#);
        tell.send(KeyCheck::Wrong).unwrap();
        let snapshot = settle(board);
        assert!(setup.saved.lock().unwrap().is_none());
        assert!(snapshot.contains("한두 시간 뒤"), "{snapshot}");
        assert!(!snapshot.contains("wrongkey"));
        // 줄 바꿈이나 공백이 든 키는 부르지도 않는다.
        board.command(r#"{"kma-key":"ab cd\n"}"#);
        assert!(board.snapshot().contains("인증키 모양이 아닙니다"));
        assert_eq!(setup.checks.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_late_check_does_not_undo_a_clear() {
        let (board, setup) = weather_board();
        let (tell, answer) = mpsc::channel();
        *setup.answer.lock().unwrap() = Some(answer);
        board.command(r#"{"kma-key":"first"}"#);
        assert!(board.snapshot().contains(r#""checking":true"#));
        board.command(r#"{"kma-key-clear":""}"#);
        tell.send(KeyCheck::Good).unwrap();
        thread::sleep(Duration::from_millis(50));
        assert!(setup.saved.lock().unwrap().is_none());
        assert!(!board.snapshot().contains("확인했습니다"));
    }

    #[test]
    fn a_clear_waits_for_a_save_in_progress_and_wins() {
        let (board, setup) = weather_board();
        // 저장이 시작된 뒤 지우기가 와도 키가 남지 않는다.
        let (tell, answer) = mpsc::channel();
        *setup.answer.lock().unwrap() = Some(answer);
        board.command(r#"{"kma-key":"first"}"#);
        let io = board.key_io.lock().unwrap();
        tell.send(KeyCheck::Good).unwrap();
        thread::sleep(Duration::from_millis(20));
        board.command(r#"{"kma-key-clear":""}"#);
        drop(io);
        wait_until(|| {
            setup.saved.lock().unwrap().is_none() && !board.snapshot().contains("확인했습니다")
        });
        thread::sleep(Duration::from_millis(30));
        assert!(setup.saved.lock().unwrap().is_none());
    }

    struct Claude {
        on: Mutex<bool>,
        fail: bool,
    }

    impl ClaudeAnswers for Claude {
        fn on(&self) -> bool {
            *self.on.lock().unwrap()
        }
        fn set(&self, on: bool) -> Result<(), String> {
            if self.fail {
                return Err("클로드 설정 파일을 읽지 못했습니다".into());
            }
            *self.on.lock().unwrap() = on;
            Ok(())
        }
    }

    struct FakeUpdate {
        newer: Option<String>,
        fail_install: bool,
        installed: Mutex<Vec<String>>,
        beta: Mutex<bool>,
        checks: Mutex<u32>,
    }

    impl SelfUpdate for FakeUpdate {
        fn check(&self) -> Result<Option<String>, String> {
            *self.checks.lock().unwrap() += 1;
            Ok(self.newer.clone())
        }
        fn beta(&self) -> bool {
            *self.beta.lock().unwrap()
        }
        fn set_beta(&self, on: bool) -> Result<(), String> {
            *self.beta.lock().unwrap() = on;
            Ok(())
        }
        fn install(&self, version: &str) -> Result<(), String> {
            self.installed.lock().unwrap().push(version.to_owned());
            if self.fail_install {
                Err("받은 파일이 릴리즈와 다릅니다".to_owned())
            } else {
                Ok(())
            }
        }
    }

    fn update_board(
        newer: Option<&str>,
        fail_install: bool,
    ) -> (&'static Board, &'static FakeUpdate) {
        let update: &'static FakeUpdate = Box::leak(Box::new(FakeUpdate {
            newer: newer.map(str::to_owned),
            fail_install,
            installed: Mutex::default(),
            beta: Mutex::default(),
            checks: Mutex::default(),
        }));
        let keys: &'static MemoryKeys = Box::leak(Box::default());
        let requests: &'static PairRequests = Box::leak(Box::default());
        let computer = Computer {
            name: "맥".into(),
            version: "0.1.0".into(),
            key: [7; KEY_LEN],
        };
        let board = Board::new(computer, keys, requests).with_update(update);
        (Box::leak(Box::new(board)), update)
    }

    fn wait_for(board: &Board, text: &str) {
        for _ in 0..200 {
            if board.snapshot().contains(text) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("{text} 이 보이지 않음: {}", board.snapshot());
    }

    #[test]
    fn update_row_shows_only_with_an_updater() {
        let (board, _) = weather_board();
        assert!(board.snapshot().contains(r#""update":null"#));
        let (board, _) = update_board(None, false);
        assert!(board.snapshot().contains(r#""update":{"step":"unknown""#));
        board.check_update();
        assert!(board.snapshot().contains(r#""step":"latest""#));
        // 새 버전이 없으면 설치 명령은 아무 일도 하지 않는다.
        board.command(r#"{"update-install":true}"#);
        assert!(board.snapshot().contains(r#""step":"latest""#));
    }

    #[test]
    fn turning_beta_on_saves_it_and_checks_again() {
        let (board, update) = update_board(None, false);
        assert!(board.snapshot().contains(r#""beta":false"#));
        board.command(r#"{"update-beta":true}"#);
        assert!(*update.beta.lock().unwrap());
        wait_for(
            board,
            r#""step":"latest","version":null,"reason":null,"beta":true"#,
        );
        assert_eq!(*update.checks.lock().unwrap(), 1);
        board.command(r#"{"update-beta":false}"#);
        wait_for(board, r#""beta":false"#);
    }

    #[test]
    fn a_newer_version_can_be_installed_and_retried_after_failure() {
        let (board, update) = update_board(Some("0.2.0"), true);
        board.check_update();
        assert!(
            board
                .snapshot()
                .contains(r#""step":"available","version":"0.2.0""#)
        );
        board.command(r#"{"update-install":true}"#);
        wait_for(
            board,
            r#""step":"failed","version":"0.2.0","reason":"받은 파일이 릴리즈와 다릅니다""#,
        );
        // 실패한 뒤 다시 누르면 같은 버전을 다시 깐다.
        board.command(r#"{"update-install":true}"#);
        for _ in 0..200 {
            if update.installed.lock().unwrap().len() == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*update.installed.lock().unwrap(), ["0.2.0", "0.2.0"]);
    }

    #[test]
    fn claude_answers_turn_on_and_off() {
        let (board, _) = weather_board();
        assert!(board.snapshot().contains(r#""claudeAnswers":null"#));
        for fail in [false, true] {
            let claude: &'static Claude = Box::leak(Box::new(Claude {
                on: Mutex::new(false),
                fail,
            }));
            let board: &'static Board = Box::leak(Box::new(
                Board::new(
                    Computer {
                        name: "맥".into(),
                        version: "0.1.0".into(),
                        key: [7; KEY_LEN],
                    },
                    Box::leak(Box::<MemoryKeys>::default()),
                    Box::leak(Box::<PairRequests>::default()),
                )
                .with_claude(claude),
            ));
            assert!(board.snapshot().contains(r#""claudeAnswers":false"#));
            board.command(r#"{"claude-answers":true}"#);
            if fail {
                assert!(board.snapshot().contains(r#""claudeAnswers":false"#));
                assert!(
                    board
                        .snapshot()
                        .contains("클로드 설정 파일을 읽지 못했습니다")
                );
            } else {
                assert!(board.snapshot().contains(r#""claudeAnswers":true"#));
                board.command(r#"{"claude-answers":false}"#);
                assert!(!claude.on());
            }
        }
    }

    /// 느린 CI 서버를 생각해 5ms 씩 최대 20초 기다린다.
    fn wait_until(done: impl Fn() -> bool) {
        for _ in 0..4000 {
            if done() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("기다려도 되지 않음");
    }

    #[test]
    fn without_weather_setup_the_row_says_unsupported() {
        let (board, _, _) = board();
        assert!(
            board
                .snapshot()
                .contains(r#""weather":{"supported":false}"#)
        );
        board.command(r#"{"kma-key":"abc"}"#);
        assert!(!board.snapshot().contains("abc"));
    }
}
