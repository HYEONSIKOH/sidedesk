//! 이 컴퓨터 앱 업데이트. 깃허브 릴리즈의 SHA256SUMS.txt 로 새 버전을 찾고, 설치 파일을 받아
//! 그 해시로 확인한 뒤 바꿔 끼운다. 받기는 운영체제에 들어 있는 curl 로 한다.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};
use sidedesk_window::SelfUpdate;

const RELEASES: &str = "https://github.com/HYEONSIKOH/sidedesk/releases";
/// 이 운영체제의 설치 파일 이름 끝(release.yml 이 올리는 이름)
#[cfg(target_os = "macos")]
const SUFFIX: &str = "-mac.dmg";
#[cfg(target_os = "windows")]
const SUFFIX: &str = "-windows-x64.zip";
/// 바꿔 끼우는 동안 잠깐 두는 새 앱 이름(맥)
#[cfg(target_os = "macos")]
const STAGED: &str = ".SideDesk-update.app";

pub struct GithubUpdate {
    /// 받은 파일과 풀어 둔 새 앱을 두는 곳
    folder: PathBuf,
}

impl GithubUpdate {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }
}

impl SelfUpdate for GithubUpdate {
    fn check(&self) -> Result<Option<String>, String> {
        let sums = fetch_text(&format!("{RELEASES}/latest/download/SHA256SUMS.txt"))?;
        let (version, _) =
            parse_sums(&sums, SUFFIX).ok_or("릴리즈에 이 컴퓨터용 파일이 없습니다")?;
        Ok(is_newer(&version, env!("CARGO_PKG_VERSION")).then_some(version))
    }

    fn install(&self, version: &str) -> Result<(), String> {
        // 버전은 주소와 파일 이름에 들어가므로 숫자와 점만 받는다.
        if !numeric(version) {
            return Err("버전 모양이 아닙니다".to_owned());
        }
        let base = format!("{RELEASES}/download/v{version}");
        let sums = fetch_text(&format!("{base}/SHA256SUMS.txt"))?;
        let hash = match parse_sums(&sums, SUFFIX) {
            Some((found, hash)) if found == version => hash,
            _ => return Err("릴리즈에 이 컴퓨터용 파일이 없습니다".to_owned()),
        };
        fs::create_dir_all(&self.folder).map_err(|_| "업데이트 폴더를 만들지 못했습니다")?;
        let name = format!("SideDesk-{version}{SUFFIX}");
        let file = self.folder.join(&name);
        download(&format!("{base}/{name}"), &file)?;
        let bytes = fs::read(&file).map_err(|_| "받은 파일을 읽지 못했습니다")?;
        if hex(&Sha256::digest(&bytes)) != hash {
            let _ = fs::remove_file(&file);
            return Err("받은 파일이 릴리즈와 다릅니다".to_owned());
        }
        replace(&self.folder, &file)?;
        let _ = fs::remove_file(&file);
        sidedesk_window::quit()
    }
}

/// SHA256SUMS.txt 에서 이 운영체제 파일의 (버전, 해시)
pub fn parse_sums(text: &str, suffix: &str) -> Option<(String, String)> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.to_ascii_lowercase();
        let name = parts.next()?.trim_start_matches('*');
        let version = name.strip_prefix("SideDesk-")?.strip_suffix(suffix)?;
        let good = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        let shaped = numeric(version);
        (good && shaped).then(|| (version.to_owned(), hash))
    })
}

/// 점으로 나눈 숫자를 앞에서부터 비교한다. 모르는 모양이면 새것이 아니다.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |text: &str| -> Option<Vec<u64>> {
        text.split('.').map(|part| part.parse().ok()).collect()
    };
    match (parse(candidate), parse(current)) {
        (Some(mut a), Some(mut b)) => {
            let len = a.len().max(b.len());
            a.resize(len, 0);
            b.resize(len, 0);
            a > b
        }
        _ => false,
    }
}

/// "0.2.0" 처럼 점으로 나눈 숫자뿐인지(빈 칸 없이)
fn numeric(version: &str) -> bool {
    version
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn curl() -> Command {
    #[cfg(target_os = "windows")]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut command = Command::new(Path::new(&root).join("System32").join("curl.exe"));
        no_window(&mut command);
        command
    }
    #[cfg(not(target_os = "windows"))]
    Command::new("/usr/bin/curl")
}

/// 작은 글(SHA256SUMS.txt)을 받는다.
fn fetch_text(url: &str) -> Result<String, String> {
    let output = curl()
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--max-time",
            "30",
            "--max-filesize",
            "65536",
        ])
        .arg(url)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "curl 을 찾지 못했습니다")?;
    if !output.status.success() {
        return Err("깃허브에 릴리즈가 아직 없거나 인터넷에 닿지 못했습니다".to_owned());
    }
    String::from_utf8(output.stdout).map_err(|_| "릴리즈 목록 모양이 이상합니다".to_owned())
}

fn download(url: &str, to: &Path) -> Result<(), String> {
    let status = curl()
        .args(["-fsSL", "--proto", "=https", "--max-time", "1800", "-o"])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "curl 을 찾지 못했습니다")?;
    if status.success() {
        Ok(())
    } else {
        let _ = fs::remove_file(to);
        Err("설치 파일을 받지 못했습니다".to_owned())
    }
}

fn run(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// 실행 중인 SideDesk.app 의 위치. 앱 묶음 밖(개발 중)이면 없음
#[cfg(target_os = "macos")]
fn running_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bundle = exe.ancestors().nth(3)?;
    (bundle.extension().is_some_and(|ext| ext == "app")
        && exe.parent()?.ends_with("Contents/MacOS"))
    .then(|| bundle.to_path_buf())
}

/// dmg 를 열어 새 SideDesk.app 을 지금 앱 옆에 두고, 앱이 끝나면 바꿔 끼워 다시 여는 셸을 띄운다.
#[cfg(target_os = "macos")]
fn replace(folder: &Path, dmg: &Path) -> Result<(), String> {
    let bundle = running_bundle().ok_or("SideDesk.app 으로 실행할 때만 업데이트할 수 있습니다")?;
    let parent = bundle.parent().ok_or("앱 폴더를 찾지 못했습니다")?;
    let staged = parent.join(STAGED);
    let mount = folder.join("mount");
    let _ = run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-quiet", "-force"])
        .arg(&mount));
    fs::create_dir_all(&mount).map_err(|_| "업데이트 폴더를 만들지 못했습니다")?;
    if !run(Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(&mount)
        .arg(dmg))
    {
        return Err("설치 파일을 열지 못했습니다".to_owned());
    }
    let _ = fs::remove_dir_all(&staged);
    let copied = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("SideDesk.app"))
        .arg(&staged));
    let _ = run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-quiet"])
        .arg(&mount));
    if !copied || !staged.join("Contents/Info.plist").is_file() {
        let _ = fs::remove_dir_all(&staged);
        return Err(format!(
            "새 앱을 {} 에 두지 못했습니다(폴더 쓰기 권한)",
            parent.display()
        ));
    }
    // 이 앱이 끝나길 기다렸다가 옛 앱을 치우고 새 앱을 그 자리에 두고 연다. 옮기다 실패하면 옛 앱을 되살린다.
    const SCRIPT: &str = r#"pid=$1; old=$2; new=$3
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
rm -rf "$old.old"
if mv "$old" "$old.old" && mv "$new" "$old"; then rm -rf "$old.old"; else [ -d "$old" ] || mv "$old.old" "$old"; fi
open "$old""#;
    Command::new("/bin/sh")
        .args(["-c", SCRIPT, "sidedesk-update"])
        .arg(std::process::id().to_string())
        .arg(&bundle)
        .arg(&staged)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "바꿔 끼우기를 시작하지 못했습니다")?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn no_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW
    command.creation_flags(0x0800_0000);
}

/// zip 을 풀어 두고, 앱이 끝나면 실행 파일 폴더에 덮어쓴 뒤 다시 여는 파워셸을 띄운다.
#[cfg(target_os = "windows")]
fn replace(folder: &Path, zip: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|_| "실행 파일 위치를 찾지 못했습니다")?;
    let dir = exe.parent().ok_or("실행 파일 폴더를 찾지 못했습니다")?;
    let name = exe.file_name().ok_or("실행 파일 이름을 찾지 못했습니다")?;
    // 앱을 끄기 전에 실행 파일 폴더에 쓸 수 있는지 본다(Program Files 등).
    let probe = dir.join(".sidedesk-update-probe");
    fs::write(&probe, b"").map_err(|_| {
        format!(
            "{} 에 쓸 수 없어 업데이트하지 못합니다(쓸 수 있는 폴더로 옮기세요)",
            dir.display()
        )
    })?;
    let _ = fs::remove_file(&probe);
    let staged = folder.join("new");
    let _ = fs::remove_dir_all(&staged);
    fs::create_dir_all(&staged).map_err(|_| "업데이트 폴더를 만들지 못했습니다")?;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let system = Path::new(&root).join("System32");
    let mut tar = Command::new(system.join("tar.exe"));
    no_window(&mut tar);
    if !run(tar.arg("-xf").arg(zip).arg("-C").arg(&staged)) || !staged.join(name).is_file() {
        let _ = fs::remove_dir_all(&staged);
        return Err("설치 파일을 풀지 못했습니다".to_owned());
    }
    // 앱이 끝나길 기다렸다가 파일마다 옛 파일을 .old 로 돌려 두고 새 파일을 넣는다.
    // 하나라도 끝내 실패하면 넣은 것을 되돌리고 옛 앱을 연다.
    const SCRIPT: &str = r#"param($p, $from, $to, $exe)
Wait-Process -Id $p -ErrorAction SilentlyContinue
$done = @()
$ok = $true
foreach ($f in Get-ChildItem -LiteralPath $from -File) {
  $target = Join-Path $to $f.Name
  $old = "$target.old"
  $moved = $false
  for ($i = 0; $i -lt 20; $i++) {
    try {
      if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Force -ErrorAction Stop }
      if (Test-Path -LiteralPath $target) { Rename-Item -LiteralPath $target -NewName ($f.Name + '.old') -ErrorAction Stop }
      Copy-Item -LiteralPath $f.FullName -Destination $target -Force -ErrorAction Stop
      $moved = $true
      break
    } catch {
      if ((Test-Path -LiteralPath $old) -and -not (Test-Path -LiteralPath $target)) {
        Rename-Item -LiteralPath $old -NewName $f.Name -ErrorAction SilentlyContinue
      }
      Start-Sleep -Milliseconds 500
    }
  }
  if (-not $moved) { $ok = $false; break }
  $done += $target
}
foreach ($t in $done) {
  if ($ok) {
    Remove-Item -LiteralPath "$t.old" -Force -ErrorAction SilentlyContinue
  } else {
    Remove-Item -LiteralPath $t -Force -ErrorAction SilentlyContinue
    Rename-Item -LiteralPath "$t.old" -NewName (Split-Path $t -Leaf) -ErrorAction SilentlyContinue
  }
}
Remove-Item -LiteralPath $from -Recurse -Force -ErrorAction SilentlyContinue
Start-Process -FilePath (Join-Path $to $exe)
"#;
    let script = folder.join("update.ps1");
    fs::write(&script, SCRIPT).map_err(|_| "업데이트 폴더에 쓰지 못했습니다")?;
    let mut shell = Command::new(system.join("WindowsPowerShell\\v1.0\\powershell.exe"));
    no_window(&mut shell);
    shell
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-p")
        .arg(std::process::id().to_string())
        .arg("-from")
        .arg(&staged)
        .arg("-to")
        .arg(dir)
        .arg("-exe")
        .arg(name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "바꿔 끼우기를 시작하지 못했습니다")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4";

    #[test]
    fn finds_this_computers_file_in_the_sums() {
        let text = format!(
            "{HASH}  SideDesk-0.2.0-mac.dmg\n{HASH}  SideDesk-0.2.0-windows-x64.zip\n{HASH}  SideDesk-0.2.0.apk\n"
        );
        assert_eq!(
            parse_sums(&text, "-mac.dmg"),
            Some(("0.2.0".to_owned(), HASH.to_owned()))
        );
        assert_eq!(
            parse_sums(&text, "-windows-x64.zip").map(|found| found.0),
            Some("0.2.0".to_owned())
        );
        // 이진 표시(*)가 붙어도 읽는다.
        assert!(parse_sums(&format!("{HASH} *SideDesk-1.0.0-mac.dmg"), "-mac.dmg").is_some());
    }

    #[test]
    fn rejects_odd_sums() {
        assert_eq!(parse_sums("", "-mac.dmg"), None);
        assert_eq!(parse_sums("abc  SideDesk-0.2.0-mac.dmg", "-mac.dmg"), None);
        let path = format!("{HASH}  SideDesk-../../x-mac.dmg");
        assert_eq!(parse_sums(&path, "-mac.dmg"), None);
        let other = format!("{HASH}  Other-0.2.0-mac.dmg");
        assert_eq!(parse_sums(&other, "-mac.dmg"), None);
    }

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("0.2.0-beta", "0.1.0"));
        assert!(!numeric("0..1"));
        assert!(!numeric(".."));
        assert!(numeric("0.10.2"));
    }
}
