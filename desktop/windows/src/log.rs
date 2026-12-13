//! 블루투스 연결 단계를 %APPDATA%\SideDesk\bluetooth.log 에 한 줄씩 적는다.
//! 창만 뜨는 앱이라 다른 곳에서는 볼 수 없어서다. 1MB 를 넘으면 앞 파일을 .old 로 돌린다.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "bluetooth.log";
const LIMIT: u64 = 1024 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

fn path() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("APPDATA")?).join("SideDesk");
    fs::create_dir_all(&folder).ok()?;
    Some(folder.join(FILE))
}

/// 세계 표준시 날짜와 시각(초까지)
fn stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // 1970-01-01 부터 센 날 수를 날짜로 바꾼다(그레고리력).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

pub fn note(text: &str) {
    let Some(path) = path() else {
        return;
    };
    let _guard = LOCK.lock().unwrap_or_else(|lock| lock.into_inner());
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > LIMIT) {
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{} {text}", stamp());
    }
}
