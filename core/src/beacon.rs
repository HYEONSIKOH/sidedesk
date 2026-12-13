//! 블루투스 알림 신호에 싣는 값. 컴퓨터와 기기가 같은 코드로 만든다.

use sha2::{Digest, Sha256};

use crate::KEY_LEN;

/// SideDesk 블루투스 서비스 UUID. 알림 신호의 서비스 데이터에 쓴다.
pub const BLE_SERVICE: &str = "5d1d5e5c-7a3b-4c1e-9f20-0b1e5d35c001";
pub const BEACON_LEN: usize = 8;
/// 알림 신호 서비스 데이터: L2CAP PSM 2바이트(큰 끝) + 알림 신호 지문 8바이트.
pub const SERVICE_DATA_LEN: usize = 2 + BEACON_LEN;

/// 기기 공개 키로 만든 알림 신호 지문. 컴퓨터는 이 값으로 등록된 기기인지 붙기 전에 안다.
pub fn beacon(key: &[u8; KEY_LEN]) -> [u8; BEACON_LEN] {
    let digest = Sha256::new()
        .chain_update(b"sidedesk beacon")
        .chain_update(key)
        .finalize();
    let mut out = [0; BEACON_LEN];
    out.copy_from_slice(&digest[..BEACON_LEN]);
    out
}

/// 서비스 데이터를 PSM 과 알림 신호 지문으로 나눈다. 길이가 틀리면 None.
pub fn parse_service_data(data: &[u8]) -> Option<(u16, [u8; BEACON_LEN])> {
    if data.len() != SERVICE_DATA_LEN {
        return None;
    }
    let psm = u16::from_be_bytes([data[0], data[1]]);
    let mut mark = [0; BEACON_LEN];
    mark.copy_from_slice(&data[2..]);
    Some((psm, mark))
}

/// GATT 로 주고받는 통로(윈도우처럼 L2CAP 채널을 열 수 없는 컴퓨터용).
/// 컴퓨터가 폰에게 쓰는 특성(쓰기, 응답 없이 쓰기)
pub const BLE_DATA_IN: &str = "5d1d5e5c-7a3b-4c1e-9f20-0b1e5d35c004";
/// 폰이 컴퓨터에게 알리는 특성(알림). 컴퓨터가 알림을 켜면 그 컴퓨터와의 연결이 시작된다.
pub const BLE_DATA_OUT: &str = "5d1d5e5c-7a3b-4c1e-9f20-0b1e5d35c005";

/// 기종 이름을 싣는 서비스 UUID. 스캔 응답에 따로 싣는다(알림 신호 본문은 PSM 과 지문으로 꽉 찬다).
pub const BLE_MODEL: &str = "5d1d5e5c-7a3b-4c1e-9f20-0b1e5d35c003";
/// 스캔 응답 31바이트에서 128비트 UUID 서비스 데이터 머리(18바이트)를 빼고 남는 자리 안
pub const MODEL_DATA_MAX: usize = 12;

/// 기종 이름(예: SM-A716S)을 서비스 데이터로. 길면 글자 경계에서 자른다.
pub fn model_data(model: &str) -> Vec<u8> {
    let model = model.trim();
    let mut end = model.len().min(MODEL_DATA_MAX);
    while !model.is_char_boundary(end) {
        end -= 1;
    }
    model.as_bytes()[..end].to_vec()
}

/// 서비스 데이터에서 기종 이름. 비었거나 길거나 글자가 아니면 None.
pub fn parse_model_data(data: &[u8]) -> Option<String> {
    if data.len() > MODEL_DATA_MAX {
        return None;
    }
    let text = std::str::from_utf8(data).ok()?.trim();
    (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

pub fn service_data(psm: u16, key: &[u8; KEY_LEN]) -> Vec<u8> {
    let mut data = psm.to_be_bytes().to_vec();
    data.extend_from_slice(&beacon(key));
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_data_fits_and_round_trips() {
        assert_eq!(
            parse_model_data(&model_data(" SM-A716S ")),
            Some("SM-A716S".to_owned())
        );
        let long = model_data("갤럭시가아주긴이름");
        assert!(long.len() <= MODEL_DATA_MAX);
        assert_eq!(
            parse_model_data(&long),
            Some("갤럭시가".to_owned()),
            "글자 경계에서 자름"
        );
        assert_eq!(parse_model_data(b""), None);
        assert_eq!(parse_model_data(&[0xff, 0xfe]), None);
        assert_eq!(parse_model_data(b"a\nb"), None);
    }

    #[test]
    fn service_data_round_trips() {
        let key = [9; KEY_LEN];
        let data = service_data(131, &key);
        assert_eq!(data.len(), SERVICE_DATA_LEN);
        assert_eq!(parse_service_data(&data), Some((131, beacon(&key))));
        assert_eq!(parse_service_data(&data[1..]), None);
    }

    #[test]
    fn different_keys_give_different_beacons() {
        assert_ne!(beacon(&[1; KEY_LEN]), beacon(&[2; KEY_LEN]));
    }
}
