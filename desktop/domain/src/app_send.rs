//! 폰 앱 새 판을 지금 이어진 길(USB, 블루투스)로 폰에 보낸다.
//! 폰은 받은 만큼을 알리고(AppAck), 컴퓨터는 그 자리부터 한 조각씩 보낸다.

use std::sync::Arc;

use sidedesk_core::{AppChunk, AppOffer, Body};

use crate::port::PortError;

/// 한 조각 크기. 암호화 메시지 상한(64KB) 안에 머리를 두고 넉넉히 남긴다.
pub const APP_CHUNK: usize = 48 * 1024;

/// 폰에 보낼 폰 앱 파일
#[derive(Debug, PartialEq, Eq)]
pub struct AppFile {
    pub version: String,
    pub bytes: Vec<u8>,
    pub sha256: [u8; 32],
}

/// 보낼 폰 앱을 내놓는 곳(폴더나 릴리즈)
pub trait PhoneApp: Send + Sync {
    /// 보낼 수 있는 폰 앱 버전. 가볍게 알아낸다.
    fn version(&self) -> Option<String>;
    /// 파일 내용. 읽거나 받느라 오래 걸릴 수 있다.
    fn file(&self) -> Result<Arc<AppFile>, PortError>;
}

/// 받은 버전이 지금 폰 앱보다 새것인가. 숫자 점 버전(1.2.3)만 견준다. 모르면 거짓.
pub fn is_newer(offered: &str, current: &str) -> bool {
    fn parts(text: &str) -> Option<Vec<u64>> {
        let text = text.trim().trim_start_matches('v');
        if text.is_empty() {
            return None;
        }
        text.split('.').map(|part| part.parse().ok()).collect()
    }
    match (parts(offered), parts(current)) {
        (Some(a), Some(b)) => {
            let len = a.len().max(b.len());
            let pad = |v: &Vec<u64>, i: usize| v.get(i).copied().unwrap_or(0);
            (0..len)
                .map(|i| pad(&a, i).cmp(&pad(&b, i)))
                .find(|order| order.is_ne())
                .is_some_and(|order| order.is_gt())
        }
        _ => false,
    }
}

/// 한 연결에서 보내는 중인 폰 앱
pub struct Sending {
    file: Arc<AppFile>,
}

impl Sending {
    pub fn new(file: Arc<AppFile>) -> Self {
        Self { file }
    }

    pub fn total(&self) -> u64 {
        self.file.bytes.len() as u64
    }

    pub fn offer(&self) -> Body {
        Body::AppOffer(AppOffer {
            version: self.file.version.clone(),
            size: self.total(),
            sha256: self.file.sha256.to_vec(),
        })
    }

    /// 폰이 received 까지 받았다. 다음 조각. 다 보냈거나 이상한 자리면 None.
    pub fn chunk(&self, received: u64) -> Option<Body> {
        let start = usize::try_from(received).ok()?;
        if start >= self.file.bytes.len() {
            return None;
        }
        let end = (start + APP_CHUNK).min(self.file.bytes.len());
        Some(Body::AppChunk(AppChunk {
            offset: received,
            data: self.file.bytes[start..end].to_vec(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(is_newer("0.1.1", "0.1"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("0.1.0", ""), "모르면 보내지 않음");
        assert!(!is_newer("이상함", "0.1.0"));
    }

    #[test]
    fn sends_in_chunks_from_where_the_phone_is() {
        let file = Arc::new(AppFile {
            version: "0.2.0".into(),
            bytes: vec![7; APP_CHUNK * 2 + 10],
            sha256: [0; 32],
        });
        let sending = Sending::new(file);
        let Some(Body::AppChunk(first)) = sending.chunk(0) else {
            panic!()
        };
        assert_eq!((first.offset, first.data.len()), (0, APP_CHUNK));
        let Some(Body::AppChunk(last)) = sending.chunk((APP_CHUNK * 2) as u64) else {
            panic!()
        };
        assert_eq!(last.data.len(), 10);
        assert!(sending.chunk(sending.total()).is_none(), "다 보냄");
        assert!(sending.chunk(u64::MAX).is_none());
    }
}
