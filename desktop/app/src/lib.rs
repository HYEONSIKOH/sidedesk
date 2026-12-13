mod asks;
mod prefs;
mod shortcuts_file;
mod store;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod update;

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use sidedesk_domain::{
    Active, Cadence, ComputerName, Context, Ended, Hub, Keys, Note, PairRequests, PhoneLinks,
    Prompt, Report, Timing, keep_connected, serve,
};
use sidedesk_link::{AdbLinks, UsbmuxLinks};
#[cfg(target_os = "macos")]
use sidedesk_mac::{
    ChoosePlayer, MacGet, MacKeychain, MacLauncher, MacMeter, MacName as Name, MacPlace, MacPlayer,
    MacProcesses, MacSpeaker, NowPlaying,
};
use sidedesk_window::{Board, Computer};
#[cfg(target_os = "windows")]
use sidedesk_windows::{
    WinGet, WindowsLauncher, WindowsMeter, WindowsName as Name, WindowsPlayer, WindowsProcesses,
    WindowsSecrets, WindowsSpeaker,
};

use crate::prefs::WeatherPrefs;
use crate::shortcuts_file::ShortcutsFile;
use crate::store::FileKeys;

const USAGE: &str =
    "사용: sidedesk-cli pair (터미널에서 기기 등록) | sidedesk-cli run (창 없이 연결 유지)";

fn finish(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// 콘솔용 `sidedesk-cli`: 터미널에서 기기를 등록하거나 창 없이 연결을 유지한다.
pub fn cli() -> ExitCode {
    let command = std::env::args().nth(1);
    finish(match command.as_deref() {
        Some("pair") => pair(),
        Some("run") => run(),
        // 클로드 코드 훅. 사람이 부르는 명령이 아니라 사용법에는 넣지 않는다.
        Some(asks::HOOK_WORD) => store::folder()
            .map_err(|e| e.0)
            .and_then(|folder| asks::hook(&folder)),
        _ => Err(USAGE.to_owned()),
    })
}

/// 창 프로그램 `sidedesk`: 설정 창과 트레이. 터미널 명령은 `sidedesk-cli` 로.
/// 맥은 예전처럼 `sidedesk pair`, `sidedesk run` 도 받는다(윈도우 창 프로그램은 터미널 글을 못 쓴다).
pub fn gui() -> ExitCode {
    let command = std::env::args().nth(1);
    match command.as_deref() {
        #[cfg(not(target_os = "windows"))]
        None => finish(window()),
        #[cfg(not(target_os = "windows"))]
        Some(_) => cli(),
        // 창 프로그램은 터미널 글이 보이지 않으므로 오류(이미 실행 중 등)는 알림 창으로 보인다.
        #[cfg(target_os = "windows")]
        None => match window() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                alert(&error);
                ExitCode::FAILURE
            }
        },
        #[cfg(target_os = "windows")]
        Some(_) => {
            alert("터미널에서는 sidedesk-cli 를 쓰세요(sidedesk-cli pair, sidedesk-cli run)");
            ExitCode::from(2)
        }
    }
}

#[cfg(target_os = "windows")]
fn alert(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("SideDesk"));
    // SAFETY: 널 끝 글자 둘, 주인 창 없음
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        )
    };
}

struct Terminal;

impl Report for Terminal {
    fn note(&self, phone: &str, note: Note) {
        match note {
            Note::Connected { .. } => println!("{phone}: 연결됨"),
            Note::Paired { .. } => println!("{phone}: 등록함"),
            Note::Lost(reason) => eprintln!("{phone}: {reason}"),
            Note::Refused(reason) => eprintln!("{phone}: {reason}. 기기를 다시 꽂을 때까지 기다림"),
            Note::Stranger { .. } | Note::PhoneApp { .. } | Note::AppProgress { .. } => {}
            Note::AppDone(Ok(())) => println!("{phone}: 폰 앱을 보냄, 폰에서 설치를 누르세요"),
            Note::AppDone(Err(reason)) => eprintln!("{phone}: 폰 앱을 보내지 못함: {reason}"),
        }
    }
}

impl Prompt for Terminal {
    fn ask(&self, _phone: &str, code: &str) -> Receiver<bool> {
        println!("기기에 표시된 번호가 {code} 이면 y, 아니면 n 을 입력하고 엔터");
        let (answer, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            if std::io::stdin().lock().read_line(&mut line).is_ok() {
                let _ = answer.send(line.trim().eq_ignore_ascii_case("y"));
            }
        });
        receiver
    }
}

/// 성능과 프로세스만 모으는 묶음. 날씨는 `hub` 가 더한다.
#[cfg(target_os = "macos")]
fn collectors() -> Hub {
    Hub::new(
        Box::new(MacMeter::default()),
        Box::new(MacProcesses::default()),
        Cadence::default(),
    )
}

#[cfg(target_os = "windows")]
fn collectors() -> Hub {
    Hub::new(
        Box::new(WindowsMeter::default()),
        Box::new(WindowsProcesses::default()),
        Cadence::default(),
    )
}

/// 단축키 설정 창 도우미
type Help = Arc<dyn sidedesk_domain::ShortcutHelp>;

/// 날씨는 운영체제의 HTTP(맥 NSURLSession, 윈도우 WinHTTP)로 받고 키는 운영체제 보관소에 둔다.
#[cfg(target_os = "macos")]
fn hub(folder: &Path) -> (Hub, Arc<WeatherPrefs>, Help) {
    let get: Arc<dyn sidedesk_weather::Get> = Arc::new(MacGet::default());
    let prefs = Arc::new(WeatherPrefs::new(
        folder.join("weather.txt"),
        Box::new(MacKeychain::default()),
        Some(Arc::clone(&get)),
    ));
    let weather = sidedesk_weather::Chooser::new(prefs.clone(), get);
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let hub = collectors()
        .with_weather(
            Box::new(weather),
            sidedesk_domain::WeatherCadence::default(),
        )
        // 날씨는 폰이 아니라 이 맥의 위치로 받는다(폰이 실내, 비행기 모드면 위치가 없다).
        .with_here(Box::new(MacPlace::default()));
    // AI 세션 기록과 gh, glab 은 홈 폴더 아래를 본다.
    let hub = match home {
        Some(home) => hub.with_ai(
            Box::new(sidedesk_agents::Agents::new(home.clone())),
            Some(Box::new(sidedesk_forge::Forgery::system(home))),
            sidedesk_domain::AiCadence::default(),
        ),
        None => hub,
    };
    // 클로드 선택지 질문을 폰에서 답한다(설정 창에서 훅을 켠 경우).
    let hub = hub.with_asks(Box::new(asks::FileAsks::new(folder)));
    let launcher = Arc::new(MacLauncher::new(
        std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default(),
    ));
    let installed: std::collections::HashSet<String> =
        sidedesk_domain::ShortcutHelp::apps(launcher.as_ref())
            .into_iter()
            .map(|app| app.bundle)
            .collect();
    let starter = mac_starter(&installed, &home_dir());
    let deck = sidedesk_domain::Deck::new(
        Box::new(ShortcutsFile::new(folder).with_starter(starter)),
        launcher.clone(),
    );
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    let cache = home.join("Library/Caches/SideDesk");
    let jukebox = sidedesk_domain::Jukebox::new(
        player(home, cache),
        Box::new(MacSpeaker),
        sidedesk_domain::MusicCadence::default(),
    );
    (
        hub.with_shortcuts(deck).with_music(Arc::new(jukebox)),
        prefs,
        launcher,
    )
}

#[cfg(target_os = "macos")]
fn home_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
}

/// 처음 쓰는 윈도우의 단축키. 설치되지 않은 앱은 뺀다.
/// 앱 ID(AppsFolder)는 기기마다 같은 것을 먼저 찾고, 기기마다 다른 것(작업 관리자)은 이름으로 찾는다.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_starter(
    apps: &[sidedesk_domain::AppChoice],
    home: &Path,
) -> Vec<sidedesk_domain::Shortcut> {
    use sidedesk_domain::{Action, Shortcut, SystemAction};
    let item = |name: &str, icon: &str, color: &str, action: Action| Shortcut {
        id: 0,
        name: name.to_owned(),
        icon: icon.to_owned(),
        color: color.to_owned(),
        action,
    };
    // 앞의 ID 부터 찾고, 없으면 이름으로 찾는다.
    let app = |ids: &[&str], names: &[&str], name: &str, icon: &str, color: &str| {
        let found = ids
            .iter()
            .find_map(|id| apps.iter().find(|app| app.bundle == *id))
            .or_else(|| {
                names
                    .iter()
                    .find_map(|wanted| apps.iter().find(|app| app.name == *wanted))
            })?;
        Some(item(
            name,
            icon,
            color,
            Action::App {
                bundle: found.bundle.clone(),
                label: name.to_owned(),
            },
        ))
    };
    [
        app(
            &[
                "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
                "Microsoft.PowerShell_8wekyb3d8bbwe!App",
                r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe",
            ],
            &[],
            "터미널",
            "terminal",
            "slate",
        ),
        Some(item(
            "파일 탐색기",
            "folder",
            "sand",
            Action::Open {
                path: home.to_string_lossy().into_owned(),
            },
        )),
        app(
            &["Microsoft.VisualStudioCode"],
            &["Visual Studio Code"],
            "VS Code",
            "code",
            "sky",
        ),
        Some(item(
            "브라우저",
            "browser",
            "teal",
            Action::Url {
                url: "https://github.com".to_owned(),
            },
        )),
        app(
            &["SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"],
            &["Spotify"],
            "Spotify",
            "music",
            "green",
        ),
        app(
            &["Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"],
            &["계산기", "Calculator"],
            "계산기",
            "calculator",
            "gray",
        ),
        app(
            &["windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"],
            &[],
            "설정",
            "settings",
            "gray",
        ),
        app(&[], &["작업 관리자", "Task Manager"], "작업 관리자", "activity", "green"),
        Some(item(
            "음소거",
            "volume",
            "orange",
            Action::System {
                action: SystemAction::Mute,
            },
        )),
        Some(item(
            "잠금",
            "lock",
            "rose",
            Action::System {
                action: SystemAction::Lock,
            },
        )),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// 처음 쓰는 맥의 단축키. 설치되지 않은 앱은 뺀다.
#[cfg(target_os = "macos")]
fn mac_starter(
    installed: &std::collections::HashSet<String>,
    home: &Path,
) -> Vec<sidedesk_domain::Shortcut> {
    use sidedesk_domain::{Action, Shortcut, SystemAction};
    let item = |name: &str, icon: &str, color: &str, action: Action| Shortcut {
        id: 0,
        name: name.to_owned(),
        icon: icon.to_owned(),
        color: color.to_owned(),
        action,
    };
    let app = |bundle: &str, name: &str, icon: &str, color: &str| {
        installed.contains(bundle).then(|| {
            item(
                name,
                icon,
                color,
                Action::App {
                    bundle: bundle.to_owned(),
                    label: name.to_owned(),
                },
            )
        })
    };
    [
        app("com.apple.Terminal", "터미널", "terminal", "slate"),
        Some(item(
            "Finder",
            "folder",
            "sand",
            Action::Open {
                path: home.to_string_lossy().into_owned(),
            },
        )),
        app("com.microsoft.VSCode", "VS Code", "code", "sky"),
        Some(item(
            "브라우저",
            "browser",
            "teal",
            Action::Url {
                url: "https://github.com".to_owned(),
            },
        )),
        app("com.spotify.client", "Spotify", "music", "green"),
        app("com.apple.calculator", "계산기", "calculator", "gray"),
        app(
            "com.apple.systempreferences",
            "시스템 설정",
            "settings",
            "gray",
        ),
        app(
            "com.apple.ActivityMonitor",
            "활성 상태 보기",
            "activity",
            "green",
        ),
        Some(item(
            "음소거",
            "volume",
            "orange",
            Action::System {
                action: SystemAction::Mute,
            },
        )),
        Some(item(
            "잠금",
            "lock",
            "rose",
            Action::System {
                action: SystemAction::Lock,
            },
        )),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// 시스템 "지금 재생 중"(모든 재생 앱). 못 쓰는 동안은 음악 앱과 Spotify 만 읽고 다시 시도한다.
#[cfg(target_os = "macos")]
fn player(home: std::path::PathBuf, cache: std::path::PathBuf) -> Box<dyn sidedesk_domain::Player> {
    let apps = Box::new(MacPlayer::new(home.clone(), cache));
    let dir = NowPlaying::bundled();
    Box::new(ChoosePlayer::new(
        move || {
            let found = NowPlaying::find(dir.as_ref()?, home.clone())?;
            Some(Box::new(found) as Box<dyn sidedesk_domain::Player>)
        },
        apps,
    ))
}

#[cfg(target_os = "windows")]
fn hub(folder: &Path) -> (Hub, Arc<WeatherPrefs>, Help) {
    let get: Arc<dyn sidedesk_weather::Get> = Arc::new(WinGet::default());
    let prefs = Arc::new(WeatherPrefs::new(
        folder.join("weather.txt"),
        Box::new(WindowsSecrets::default()),
        Some(Arc::clone(&get)),
    ));
    let weather = sidedesk_weather::Chooser::new(prefs.clone(), get);
    let hub = collectors().with_weather(
        Box::new(weather),
        sidedesk_domain::WeatherCadence::default(),
    );
    // AI 세션 기록과 gh, glab 은 %USERPROFILE% 아래(.claude, .codex)를 본다.
    let hub = match std::env::home_dir() {
        Some(home) => hub.with_ai(
            Box::new(sidedesk_agents::Agents::new(home.clone())),
            Some(Box::new(sidedesk_forge::Forgery::system(home))),
            sidedesk_domain::AiCadence::default(),
        ),
        None => hub,
    };
    // 클로드 선택지 질문을 폰에서 답한다(설정 창에서 훅을 켠 경우).
    let hub = hub.with_asks(Box::new(asks::FileAsks::new(folder)));
    let launcher = Arc::new(WindowsLauncher::default());
    let starter = windows_starter(
        &sidedesk_domain::ShortcutHelp::apps(launcher.as_ref()),
        &std::env::home_dir().unwrap_or_default(),
    );
    let deck = sidedesk_domain::Deck::new(
        Box::new(ShortcutsFile::new(folder).with_starter(starter)),
        launcher.clone(),
    );
    let jukebox = sidedesk_domain::Jukebox::new(
        Box::new(WindowsPlayer::default()),
        Box::new(WindowsSpeaker),
        sidedesk_domain::MusicCadence::default(),
    );
    (
        hub.with_shortcuts(deck).with_music(Arc::new(jukebox)),
        prefs,
        launcher,
    )
}

/// 아이폰 USB. 맥은 usbmuxd 유닉스 소켓, 윈도우는 애플 장치 서비스(127.0.0.1:27015)에 접속만 한다.
fn iphones() -> UsbmuxLinks {
    #[cfg(unix)]
    let dial = sidedesk_link::UnixDial::default();
    #[cfg(windows)]
    let dial = sidedesk_link::TcpDial::default();
    UsbmuxLinks::new(Box::new(dial), sidedesk_core::IOS_USB_PORT)
}

fn run() -> Result<(), String> {
    let folder = store::folder().map_err(|e| e.0)?;
    let _lock = store::lock(&folder).map_err(|e| e.0)?;
    let (hub, _, _) = hub(&folder);
    let keys = FileKeys::new(folder);
    let context = Context {
        name: &Name,
        keys: &keys,
        prompt: &Terminal,
        report: &Terminal,
        requests: &PairRequests::default(),
        active: &Active::default(),
        hub: &hub,
        timing: Timing::default(),
    };
    println!("기기를 기다리는 중. 끝내려면 Ctrl+C");
    thread::scope(|scope| {
        scope.spawn(|| hub.run());
        scope.spawn(|| hub.run_weather());
        scope.spawn(|| hub.run_ai());
        scope.spawn(|| hub.run_forge());
        scope.spawn(|| hub.run_shortcuts());
        scope.spawn(|| hub.run_music());
        keep_connected(
            &[&AdbLinks::default(), &iphones()],
            &context,
            &AtomicBool::new(false),
        );
        hub.stop();
    });
    Ok(())
}

fn pair() -> Result<(), String> {
    let folder = store::folder().map_err(|e| e.0)?;
    let _lock = store::lock(&folder).map_err(|e| e.0)?;
    // 등록만 하므로 구독이 없고 수집도 돌리지 않는다. 날씨 설정(키체인)도 열지 않는다.
    let hub = collectors();
    let keys = FileKeys::new(folder);
    // 안드로이드(adb)와 아이폰(usbmux)을 합친 목록에서 하나. 한쪽을 쓸 수 없어도 다른 쪽은 본다.
    let (adb, iphone) = (AdbLinks::default(), iphones());
    let sources: [&dyn PhoneLinks; 2] = [&adb, &iphone];
    let mut phones = Vec::new();
    let mut errors = Vec::new();
    for links in sources {
        match links.attached() {
            Ok(list) => phones.extend(
                list.into_iter()
                    .filter(|p| p.blocked.is_none())
                    .map(|p| (links, p)),
            ),
            Err(error) => errors.push(error.0),
        }
    }
    if errors.len() == sources.len() {
        return Err(errors.join("; "));
    }
    let (links, phone) = match phones.as_slice() {
        [one] => one,
        // 한쪽(맥이면 늘 있는 usbmuxd)만 되고 기기가 없으면, 안 된 쪽의 이유(adb 꺼짐 등)를 같이 보인다.
        [] if errors.is_empty() => return Err("연결된 기기가 없음".to_owned()),
        [] => return Err(format!("연결된 기기가 없음 ({})", errors.join("; "))),
        _ => return Err("기기를 하나만 꽂고 다시 실행".to_owned()),
    };
    let mut conn = links.connect(&phone.id).map_err(|e| e.0)?;
    let context = Context {
        name: &Name,
        keys: &keys,
        prompt: &Terminal,
        report: &Terminal,
        requests: &PairRequests::default(),
        active: &Active::default(),
        hub: &hub,
        timing: Timing::default(),
    };
    match serve(
        phone,
        conn.as_mut(),
        &context,
        true,
        &AtomicBool::new(false),
    ) {
        Ok(Ended::Paired) => {
            println!("이제 sidedesk-cli run 으로 연결하거나 sidedesk 를 실행하면 됩니다");
            Ok(())
        }
        Ok(_) => Err("등록 전에 연결이 끊김".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// 맥에서 `SideDesk.app/Contents/MacOS/` 안에서 돌고 있는지
#[cfg(target_os = "macos")]
fn in_app_bundle() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.ends_with("Contents/MacOS")))
        .unwrap_or(false)
}

/// 앱에 같이 넣은 폰 앱(임시). 맥은 SideDesk.app/Contents/Resources, 윈도우는 실행 파일 옆.
fn bundled_apk() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("../Resources/SideDesk.apk"),
        dir.join("SideDesk.apk"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

/// PC 앱에 같이 묶인 폰 앱. 버전은 PC 앱과 같다(한 저장소 버전). 처음 보낼 때 한 번 읽어 둔다.
struct BundledApp {
    path: PathBuf,
    file: std::sync::OnceLock<std::sync::Arc<sidedesk_domain::AppFile>>,
}

impl sidedesk_domain::PhoneApp for BundledApp {
    fn version(&self) -> Option<String> {
        Some(env!("CARGO_PKG_VERSION").to_owned())
    }

    fn file(&self) -> Result<std::sync::Arc<sidedesk_domain::AppFile>, sidedesk_domain::PortError> {
        if let Some(file) = self.file.get() {
            return Ok(std::sync::Arc::clone(file));
        }
        let bytes = std::fs::read(&self.path).map_err(|error| {
            sidedesk_domain::PortError::new(format!("폰 앱 파일을 읽지 못함: {error}"))
        })?;
        use sha2::Digest;
        let sha256: [u8; 32] = sha2::Sha256::digest(&bytes).into();
        let file = std::sync::Arc::new(sidedesk_domain::AppFile {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            bytes,
            sha256,
        });
        Ok(std::sync::Arc::clone(self.file.get_or_init(|| file)))
    }
}

/// 안드로이드 기기에 adb 로 폰 앱을 깐다.
struct ApkInstall(PathBuf);

impl sidedesk_window::AppInstall for ApkInstall {
    fn install(&self, serial: &str) -> Result<(), sidedesk_domain::PortError> {
        let apk = std::fs::read(&self.0).map_err(|error| {
            sidedesk_domain::PortError::new(format!("앱 파일을 읽지 못함: {error}"))
        })?;
        AdbLinks::default().install(serial, &apk)
    }

    fn has_app(&self, serial: &str) -> Option<bool> {
        AdbLinks::default().has_app(serial).ok()
    }
}

/// 설정 창. 창이 열려 있는 동안 연결을 유지한다. 값들은 프로세스가 끝날 때까지 쓰므로 놓아주지 않는다.
fn window() -> Result<(), String> {
    let folder = store::folder().map_err(|e| e.0)?;
    let lock = store::lock(&folder).map_err(|e| e.0)?;
    let mode_file = folder.join("mode.txt");
    let data_folder = folder.join("WebView2");
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let update_folder = folder.join("update");
    let (hub, prefs, help) = hub(&folder);
    let prefs: &'static WeatherPrefs = Box::leak(Box::new(prefs));
    let keys: &'static FileKeys = Box::leak(Box::new(FileKeys::new(folder)));
    let identity = keys.identity().map_err(|e| e.0)?;
    let requests: &'static PairRequests = Box::leak(Box::default());
    let computer = Computer {
        name: Name.read().map_err(|e| e.0)?,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        key: identity.public,
    };
    let mut board = Board::new(computer, keys, requests).with_weather(prefs);
    let mut hub = hub;
    if let Some(apk) = bundled_apk() {
        board = board.with_install(Box::leak(Box::new(ApkInstall(apk.clone()))));
        hub = hub.with_phone_app(Box::new(BundledApp {
            path: apk,
            file: std::sync::OnceLock::new(),
        }));
    }
    let hub: &'static sidedesk_domain::Hub = Box::leak(Box::new(hub));
    if let Some(app) = hub.phone_app() {
        board = board.with_phone_app(app, hub.app_requests());
    }
    if let Some(claude) = asks::claude_hook() {
        // 켜 둔 채 앱을 옮겼으면 훅 경로를 고친다.
        claude.refresh();
        board = board.with_claude(Box::leak(Box::new(claude)));
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        board = board.with_update(Box::leak(Box::new(update::GithubUpdate::new(
            update_folder,
        ))));
    }
    let board: &'static Board = Box::leak(Box::new(board));
    thread::spawn(move || board.run_update_checks());
    let context: &'static Context = Box::leak(Box::new(Context {
        name: &Name,
        keys,
        prompt: board,
        report: board,
        requests,
        active: Box::leak(Box::default()),
        hub,
        timing: Timing::default(),
    }));
    thread::spawn(|| context.hub.run());
    thread::spawn(|| context.hub.run_weather());
    thread::spawn(|| context.hub.run_ai());
    thread::spawn(|| context.hub.run_forge());
    thread::spawn(|| context.hub.run_shortcuts());
    thread::spawn(|| context.hub.run_music());
    if let Some(jukebox) = context.hub.music() {
        let opener = Arc::clone(&help);
        let panel = sidedesk_window::MusicPanel::new(Arc::clone(jukebox), move || {
            opener.open_automation_settings()
        });
        sidedesk_window::with_music(Box::leak(Box::new(panel)));
    }
    if let Some(deck) = context.hub.shortcuts() {
        let panel = sidedesk_window::ShortcutsPanel::new(Arc::clone(deck), help);
        sidedesk_window::with_shortcuts(Box::leak(Box::new(panel)));
    }
    // 끝내기(메뉴 막대)나 로그아웃 때 돌고 있는 gh, glab 을 끝내고 나간다.
    sidedesk_window::on_exit(|| {
        context.hub.stop();
        // 블루투스 연결을 직접 놓고 나간다(다시 켠 앱이 바로 붙게).
        #[cfg(target_os = "windows")]
        sidedesk_windows::release_bluetooth();
    });
    thread::spawn(move || {
        let _lock = lock;
        let usb = AdbLinks::default();
        let iphone = iphones();
        #[cfg(target_os = "macos")]
        if in_app_bundle() {
            let air = sidedesk_mac::BleLinks::start();
            keep_connected(&[&usb, &iphone, &air], context, &AtomicBool::new(false));
            return;
        }
        // 맥 블루투스는 Info.plist 가 있는 SideDesk.app 안에서만 쓸 수 있다.
        #[cfg(target_os = "macos")]
        board.link(
            sidedesk_domain::Source::of(sidedesk_domain::Link::Ble),
            Some("블루투스를 쓰려면 SideDesk.app 으로 실행하세요".to_owned()),
        );
        // 윈도우에는 BLE L2CAP 채널을 여는 공개 API 가 없어 GATT 통로로 붙는다.
        #[cfg(target_os = "windows")]
        {
            let air = sidedesk_windows::WindowsBleLinks::start();
            keep_connected(&[&usb, &iphone, &air], context, &AtomicBool::new(false));
            return;
        }
        #[allow(unreachable_code)]
        keep_connected(&[&usb, &iphone], context, &AtomicBool::new(false));
    });
    sidedesk_window::open(board, mode_file, data_folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(name: &str, bundle: &str) -> sidedesk_domain::AppChoice {
        sidedesk_domain::AppChoice {
            name: name.to_owned(),
            bundle: bundle.to_owned(),
            icon: String::new(),
            color: String::new(),
        }
    }

    #[test]
    fn windows_starter_keeps_only_installed_apps() {
        let apps = [
            choice("PowerShell", "Microsoft.PowerShell_8wekyb3d8bbwe!App"),
            choice("계산기", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            choice("작업 관리자", "Microsoft.AutoGenerated.{49478E75}"),
        ];
        let starter = windows_starter(&apps, Path::new(r"C:\Users\a"));
        let names: Vec<&str> = starter.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "터미널",
                "파일 탐색기",
                "브라우저",
                "계산기",
                "작업 관리자",
                "음소거",
                "잠금"
            ],
            "VS Code, Spotify, 설정은 없어서 뺌"
        );
        assert!(
            matches!(
                &starter[0].action,
                sidedesk_domain::Action::App { bundle, .. } if bundle == "Microsoft.PowerShell_8wekyb3d8bbwe!App"
            ),
            "윈도우 터미널이 없으면 PowerShell"
        );
        assert!(
            matches!(
                &starter[4].action,
                sidedesk_domain::Action::App { bundle, .. } if bundle == "Microsoft.AutoGenerated.{49478E75}"
            ),
            "작업 관리자는 이름으로 찾음"
        );
    }
}
