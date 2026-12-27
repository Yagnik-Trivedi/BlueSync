//! Platform-free pieces shared by the engine and receivers: wire protocol,
//! clock sync, resampler and network playout.

pub mod clock;
pub mod playout;
pub mod proto;
pub mod resample;

/// Sender UDP port: audio out, pings in.
pub const AUDIO_PORT: u16 = 49400;
/// Sender broadcasts `proto::BEACON` here once a second.
pub const BEACON_PORT: u16 = 49401;
/// Sender HTTP + WebSocket port for the browser receiver.
pub const HTTP_PORT: u16 = 49402;
