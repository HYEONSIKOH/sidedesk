//! 클로드 코드 선택지 질문을 폰에서 답하게 하는 훅과 질문함.
//!
//! 클로드가 선택지 질문을 띄우면 PermissionRequest 훅으로 `sidedesk-cli claude-ask` 가 불린다.
//! 훅은 질문을 `asks/<번호>.ask` 로 두고 답(`<번호>.answer`)을 기다린다. SideDesk 는 질문을 폰에
//! 보내고, 폰이 고르면 답 파일을 쓴다. 터미널에서 먼저 답하면 SideDesk 가 질문 파일을 지우고,
//! 훅은 답 없이 끝난다(터미널 선택 화면은 훅과 함께 떠 있다).

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use sidedesk_core::{AiOption, AiQuestion};
use sidedesk_domain::{AskBox, PendingAsk, Picked, PortError};

const FOLDER: &str = "asks";
const ASK: &str = "ask";
const ANSWER: &str = "answer";
/// 훅이 기다리는 시간. 클로드 훅 기본 제한(10분)보다 짧게.
const WAIT: Duration = Duration::from_secs(590);
const LOOK_EVERY: Duration = Duration::from_millis(300);
/// 훅이 죽어 남은 질문 파일을 치우는 나이
const STALE: Duration = Duration::from_secs(15 * 60);
/// 클로드 설정에서 우리 훅을 알아보는 말
pub const HOOK_WORD: &str = "claude-ask";
const TOOL: &str = "AskUserQuestion";
const EVENT: &str = "PermissionRequest";

pub struct FileAsks {
    dir: PathBuf,
}

impl FileAsks {
    pub fn new(folder: &Path) -> Self {
        Self {
            dir: folder.join(FOLDER),
        }
    }

    fn path(&self, id: &str, kind: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.dir.join(format!("{id}.{kind}")))
    }
}

impl AskBox for FileAsks {
    fn pending(&self) -> Result<Vec<PendingAsk>, PortError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(PortError::new("질문 폴더를 읽지 못함")),
        };
        let mut asks = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let id = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
            let kind = path.extension().and_then(|e| e.to_str());
            // 질문 파일 없이 남은 답(훅이 먼저 끝남)과 이상한 이름은 치운다.
            let orphan = kind == Some(ANSWER)
                && id
                    .as_deref()
                    .and_then(|id| self.path(id, ASK))
                    .is_none_or(|ask| !ask.exists());
            let stray = kind == Some(ASK) && !id.as_deref().is_some_and(valid_id);
            if orphan || stray {
                let _ = fs::remove_file(&path);
                continue;
            }
            let (Some(ASK), Some(id)) = (kind, id) else {
                continue;
            };
            let read = fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            match read.and_then(|value| parse(&id, &value)) {
                Some(ask) if age(ask.at) < STALE => asks.push(ask),
                // 읽을 수 없거나 오래된 파일은 치운다(훅은 이미 끝났다).
                _ => {
                    let _ = fs::remove_file(&path);
                    if let Some(answer) = self.path(&id, ANSWER) {
                        let _ = fs::remove_file(answer);
                    }
                }
            }
        }
        Ok(asks)
    }

    fn answer(&self, id: &str, picked: &Picked) -> Result<(), PortError> {
        let failed = || PortError::new("답을 넘기지 못했습니다");
        let ask = self.path(id, ASK).ok_or_else(failed)?;
        let answer = self.path(id, ANSWER).ok_or_else(failed)?;
        if !ask.exists() {
            return Err(PortError::new("이미 답했거나 사라진 질문입니다"));
        }
        let answers: Map<String, Value> = picked
            .iter()
            .map(|(question, labels)| (question.clone(), Value::from(labels.join(", "))))
            .collect();
        write_new(&answer, &json!({ "answers": answers })).map_err(|_| failed())
    }

    fn withdraw(&self, id: &str) {
        if let Some(path) = self.path(id, ASK) {
            let _ = fs::remove_file(path);
        }
    }
}

/// 훅이 쓴 질문 파일 → 질문
fn parse(id: &str, value: &Value) -> Option<PendingAsk> {
    let session = value.get("session")?.as_str()?;
    let at = UNIX_EPOCH + Duration::from_millis(value.get("at")?.as_u64()?);
    let questions = value
        .get("questions")?
        .as_array()?
        .iter()
        .map(|q| {
            Some(AiQuestion {
                question: q.get("question")?.as_str()?.to_owned(),
                header: text(q, "header"),
                multi: q
                    .get("multiSelect")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                options: q
                    .get("options")?
                    .as_array()?
                    .iter()
                    .map(|o| {
                        Some(AiOption {
                            label: o.get("label")?.as_str()?.to_owned(),
                            description: text(o, "description"),
                        })
                    })
                    .collect::<Option<Vec<_>>>()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(PendingAsk {
        id: id.to_owned(),
        session: format!("claude:{session}"),
        questions,
        at,
    })
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn valid_id(id: &str) -> bool {
    (8..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn age(at: SystemTime) -> Duration {
    SystemTime::now()
        .duration_since(at)
        .unwrap_or(Duration::ZERO)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// 다 쓴 뒤 이름을 바꿔, 읽는 쪽이 반쯤 쓴 파일을 보지 않게 한다.
fn write_new(path: &Path, value: &Value) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    fs::write(&temporary, serde_json::to_vec(value).unwrap_or_default())?;
    fs::rename(&temporary, path)
}

/// `sidedesk-cli claude-ask`: 클로드 PermissionRequest 훅. 표준 입력의 질문을 SideDesk 에 넘기고
/// 폰 답을 기다린다. 답이 오면 표준 출력으로 클로드에 돌려주고, 아니면 아무것도 쓰지 않는다.
pub fn hook(folder: &Path) -> Result<(), String> {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|_| "입력을 읽지 못함".to_owned())?;
    let Ok(input) = serde_json::from_str::<Value>(&input) else {
        return Ok(());
    };
    if input.get("tool_name").and_then(Value::as_str) != Some(TOOL) {
        return Ok(());
    }
    // SideDesk 가 떠 있지 않으면(잠금이 비어 있으면) 기다리지 않는다.
    if crate::store::lock(folder).is_ok() {
        return Ok(());
    }
    let (Some(session), Some(tool_input)) = (
        input.get("session_id").and_then(Value::as_str),
        input.get("tool_input"),
    ) else {
        return Ok(());
    };
    let Some(questions) = tool_input.get("questions") else {
        return Ok(());
    };
    let asks = FileAsks::new(folder);
    fs::create_dir_all(&asks.dir).map_err(|_| "질문 폴더를 만들지 못함".to_owned())?;
    let id = format!(
        "{:016x}",
        RandomState::new().hash_one((std::process::id(), now_millis()))
    );
    let (Some(ask), Some(answer)) = (asks.path(&id, ASK), asks.path(&id, ANSWER)) else {
        return Ok(());
    };
    write_new(
        &ask,
        &json!({ "session": session, "at": now_millis(), "questions": questions }),
    )
    .map_err(|_| "질문을 넘기지 못함".to_owned())?;
    let deadline = Instant::now() + WAIT;
    let picked = loop {
        if let Ok(bytes) = fs::read(&answer) {
            break serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|value| value.get("answers").cloned());
        }
        if !ask.exists() || Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(LOOK_EVERY);
    };
    let _ = fs::remove_file(&answer);
    let _ = fs::remove_file(&ask);
    if let Some(answers) = picked {
        let mut updated = tool_input.clone();
        if let Some(object) = updated.as_object_mut() {
            object.insert("answers".into(), answers);
        }
        println!("{}", decision(updated));
    }
    Ok(())
}

fn decision(updated: Value) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": EVENT,
            "decision": { "behavior": "allow", "updatedInput": updated }
        }
    })
}

/// 클로드 설정(~/.claude/settings.json)에 우리 훅 한 줄을 넣고 뺀다. 다른 설정은 그대로 둔다.
pub struct ClaudeHook {
    settings: PathBuf,
    command: String,
}

impl ClaudeHook {
    /// command 는 훅이 부를 명령(실행 파일 경로와 `claude-ask`)
    pub fn new(home: &Path, program: &Path) -> Self {
        Self {
            settings: home.join(".claude").join("settings.json"),
            command: format!("\"{}\" {HOOK_WORD}", program.display()),
        }
    }

    fn read(&self) -> Result<Value, PortError> {
        match fs::read(&self.settings) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| PortError::new("클로드 설정 파일을 읽지 못했습니다")),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(json!({})),
            Err(_) => Err(PortError::new("클로드 설정 파일을 읽지 못했습니다")),
        }
    }

    /// 우리 훅이 들어 있는지
    pub fn installed(&self) -> bool {
        self.read().is_ok_and(|value| ours(&value).next().is_some())
    }

    /// 켜면 우리 줄을 (지금 경로로) 넣고, 끄면 우리 줄만 뺀다.
    pub fn set(&self, on: bool) -> Result<(), PortError> {
        let mut value = self.read()?;
        let before = value.clone();
        strip(&mut value);
        if on {
            let hooks = value
                .as_object_mut()
                .and_then(|root| {
                    root.entry("hooks")
                        .or_insert_with(|| json!({}))
                        .as_object_mut()
                })
                .ok_or_else(|| PortError::new("클로드 설정의 hooks 모양이 다릅니다"))?;
            let list = hooks
                .entry(EVENT)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .ok_or_else(|| PortError::new("클로드 설정의 hooks 모양이 다릅니다"))?;
            list.push(json!({
                "matcher": TOOL,
                "hooks": [{ "type": "command", "command": self.command, "timeout": 600 }]
            }));
        }
        if value == before {
            return Ok(());
        }
        if let Some(parent) = self.settings.parent() {
            fs::create_dir_all(parent)
                .map_err(|_| PortError::new("클로드 설정 폴더를 만들지 못했습니다"))?;
        }
        let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
        text.push('\n');
        let temporary = self.settings.with_extension("json.sidedesk.tmp");
        fs::write(&temporary, text)
            .and_then(|()| fs::rename(&temporary, &self.settings))
            .map_err(|_| PortError::new("클로드 설정 파일을 쓰지 못했습니다"))
    }

    /// 켜져 있으면 지금 실행 파일 경로로 고쳐 둔다(앱을 옮긴 경우).
    pub fn refresh(&self) {
        if self.installed() {
            let _ = self.set(true);
        }
    }
}

impl sidedesk_window::ClaudeAnswers for ClaudeHook {
    fn on(&self) -> bool {
        self.installed()
    }
    fn set(&self, on: bool) -> Result<(), String> {
        ClaudeHook::set(self, on).map_err(|error| error.0)
    }
}

/// 이 컴퓨터의 클로드 설정과 훅이 부를 실행 파일. 홈 폴더를 모르면 없음.
/// 윈도우 창 프로그램은 터미널 명령을 받지 않으므로 옆의 sidedesk-cli.exe 를 부른다.
pub fn claude_hook() -> Option<ClaudeHook> {
    let home = std::env::home_dir()?;
    let program = std::env::current_exe().ok()?;
    #[cfg(target_os = "windows")]
    let program = program.with_file_name("sidedesk-cli.exe");
    Some(ClaudeHook::new(&home, &program))
}

/// 우리 훅 명령들
fn ours(value: &Value) -> impl Iterator<Item = &Value> {
    value
        .get("hooks")
        .and_then(|hooks| hooks.get(EVENT))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| group.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter(|hook| is_ours(hook))
}

/// 우리가 넣은 명령: SideDesk 실행 파일 경로 뒤에 ` claude-ask`
fn is_ours(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(|command| {
            command.trim_end().ends_with(&format!(" {HOOK_WORD}"))
                && command.to_lowercase().contains("sidedesk")
        })
}

/// 우리 훅만 빼고, 그래서 비게 된 묶음과 목록도 뺀다.
fn strip(value: &mut Value) {
    let Some(hooks) = value.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(list) = hooks.get_mut(EVENT).and_then(Value::as_array_mut) else {
        return;
    };
    for group in list.iter_mut() {
        if let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) {
            inner.retain(|hook| !is_ours(hook));
        }
    }
    list.retain(|group| {
        group
            .get("hooks")
            .and_then(Value::as_array)
            .is_none_or(|inner| !inner.is_empty())
    });
    if list.is_empty() {
        hooks.remove(EVENT);
    }
    if hooks.is_empty()
        && let Some(root) = value.as_object_mut()
    {
        root.remove("hooks");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sidedesk-asks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put_ask(asks: &FileAsks, id: &str, at: u64) {
        fs::create_dir_all(&asks.dir).unwrap();
        write_new(
            &asks.path(id, ASK).unwrap(),
            &json!({
                "session": "s1",
                "at": at,
                "questions": [{
                    "question": "색?", "header": "색", "multiSelect": true,
                    "options": [{"label": "빨강", "description": "붉은"}, {"label": "파랑"}]
                }]
            }),
        )
        .unwrap();
    }

    #[test]
    fn pending_reads_asks_and_answers_go_to_the_hook() {
        let dir = folder("pending");
        let asks = FileAsks::new(&dir);
        assert_eq!(asks.pending().unwrap(), vec![]);
        put_ask(&asks, "0123456789abcdef", now_millis());
        let found = asks.pending().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].session, "claude:s1");
        assert!(found[0].questions[0].multi);
        assert_eq!(found[0].questions[0].options[1].label, "파랑");
        asks.answer(
            "0123456789abcdef",
            &vec![("색?".into(), vec!["빨강".into(), "파랑".into()])],
        )
        .unwrap();
        let written: Value = serde_json::from_slice(
            &fs::read(asks.path("0123456789abcdef", ANSWER).unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(written, json!({"answers": {"색?": "빨강, 파랑"}}));
        asks.withdraw("0123456789abcdef");
        assert!(asks.answer("0123456789abcdef", &vec![]).is_err());
        // 이상한 번호로는 폴더 밖을 건드리지 못한다.
        assert!(asks.answer("../../x", &vec![]).is_err());
    }

    #[test]
    fn stale_or_broken_asks_are_cleared() {
        let dir = folder("stale");
        let asks = FileAsks::new(&dir);
        put_ask(&asks, "aaaaaaaaaaaaaaaa", now_millis() - 16 * 60 * 1000);
        fs::write(asks.dir.join("bbbbbbbbbbbbbbbb.ask"), "깨진").unwrap();
        fs::write(asks.dir.join("bad.ask"), "{}").unwrap();
        fs::write(asks.dir.join("cccccccccccccccc.answer"), "{}").unwrap();
        assert_eq!(asks.pending().unwrap(), vec![]);
        assert_eq!(fs::read_dir(&asks.dir).unwrap().count(), 0);
    }

    #[test]
    fn the_hook_line_goes_in_and_out_leaving_the_rest() {
        let home = folder("hook");
        let settings = home.join(".claude/settings.json");
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let theirs = json!({
            "model": "opus",
            "hooks": {
                "PermissionRequest": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "mine"}, {"type": "command", "command": "my-claude-ask"}]}],
                "Stop": [{"hooks": [{"type": "command", "command": "other"}]}]
            }
        });
        fs::write(&settings, theirs.to_string()).unwrap();
        let hook = ClaudeHook::new(
            &home,
            Path::new("/Apps/SideDesk.app/Contents/MacOS/SideDesk"),
        );
        assert!(!hook.installed());
        hook.set(true).unwrap();
        hook.set(true).unwrap();
        assert!(hook.installed());
        let value: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
        let list = value["hooks"]["PermissionRequest"].as_array().unwrap();
        assert_eq!(list.len(), 2, "두 번 켜도 한 줄");
        assert_eq!(list[1]["matcher"], "AskUserQuestion");
        assert_eq!(
            list[1]["hooks"][0]["command"],
            "\"/Apps/SideDesk.app/Contents/MacOS/SideDesk\" claude-ask"
        );
        // 앱을 옮기면 새 경로로 고친다.
        let moved = ClaudeHook::new(&home, Path::new("/새 곳/SideDesk"));
        moved.refresh();
        let value: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
        assert_eq!(
            value["hooks"]["PermissionRequest"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            value["hooks"]["PermissionRequest"][1]["hooks"][0]["command"],
            "\"/새 곳/SideDesk\" claude-ask"
        );
        moved.set(false).unwrap();
        let value: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
        assert_eq!(value, theirs);
    }

    #[test]
    fn a_missing_settings_file_is_made_and_emptied_cleanly() {
        let home = folder("fresh");
        let hook = ClaudeHook::new(&home, Path::new("/x/SideDesk"));
        hook.set(false).unwrap();
        assert!(
            !home.join(".claude/settings.json").exists(),
            "끌 때는 만들지 않는다"
        );
        hook.set(true).unwrap();
        hook.set(false).unwrap();
        let value: Value =
            serde_json::from_slice(&fs::read(home.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(value, json!({}));
    }

    #[test]
    fn a_broken_settings_file_is_left_alone() {
        let home = folder("broken");
        let settings = home.join(".claude/settings.json");
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(&settings, "{ 깨진").unwrap();
        let hook = ClaudeHook::new(&home, Path::new("/x/SideDesk"));
        assert!(hook.set(true).is_err());
        assert_eq!(fs::read_to_string(&settings).unwrap(), "{ 깨진");
    }

    #[test]
    fn the_decision_matches_what_claude_reads() {
        let out = decision(json!({"questions": [], "answers": {"색?": "빨강"}}));
        assert_eq!(
            out["hookSpecificOutput"]["hookEventName"],
            "PermissionRequest"
        );
        assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "allow");
        assert_eq!(
            out["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]["색?"],
            "빨강"
        );
    }
}
