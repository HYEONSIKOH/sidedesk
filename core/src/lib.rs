mod beacon;
mod ios;
mod place;
mod proto;
mod session;
mod wire;

#[cfg(feature = "uniffi")]
mod phone;

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

pub use beacon::{
    BEACON_LEN, BLE_DATA_IN, BLE_DATA_OUT, BLE_MODEL, BLE_SERVICE, MODEL_DATA_MAX,
    SERVICE_DATA_LEN, beacon, model_data, parse_model_data, parse_service_data, service_data,
};
pub use ios::{BLE_INFO, IOS_USB_PORT};
pub use place::{place_tenths, valid_tenths};
pub use proto::{
    AiAlert, AiAlertKind, AiAnswer, AiAsk, AiOption, AiQuestion, AiSession, AiSessions, AiState,
    AiTool, AnswerAsk, AppAck, AppChunk, AppOffer, AppStep, Artwork, CommandResult, Forge,
    ForgeCounts, ForgeState, Hello, KillProcess, Location, MusicAction, MusicCommand, MusicPlayer,
    NowPlaying, Performance, Process, Processes, Provider, RunShortcut, ShortcutItem,
    ShortcutToggle, Shortcuts, Sky, Subscribe, View, Volume, Weather, envelope::Body,
};
pub use session::{Event, Identity, KEY_LEN, Role, Session, SessionError, VERSION};
pub use wire::{FrameReader, MAX_BODY, WireError, frame};
