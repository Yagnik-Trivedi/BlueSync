//! BlueSync engine: capture, sync and outputs (Earphone + Theater mode).

pub mod access;
pub mod cast;
pub mod clip;
mod folder;
pub mod platform;
pub mod remote;
pub mod room;
pub mod screen;
mod sender;
pub mod session;
pub mod sound;
pub mod store;

pub use sender::room_code;
pub use session::{
    Config, OutState, OutStatus, OutputCfg, ReceiverInfo, Session, restore_after_crash,
    single_instance,
};
