//! Private duplex pipe between the native desktop host and its own Rune event loop.
//! Never bound to a port, registered as a URL handler, or exposed to shared files.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::io::{self, Read, Write};

const MAX_FRAME: usize = 64 * 1024 * 1024;

/// Stable reasons for a muted preview. The host checks again at playback
/// time because settings can change while the request is in flight.
pub mod sound {
    pub const DISABLED: &str = "sound_disabled";
    pub const ZERO_VOLUME: &str = "sound_zero_volume";
    pub const PRIVACY: &str = "sound_privacy";
    pub const TEMPORARY: &str = "sound_temporary_mute";

    pub fn mute_reason(
        enabled: bool,
        volume: u64,
        temporarily_muted: bool,
    ) -> Option<&'static str> {
        if !enabled {
            Some(DISABLED)
        } else if temporarily_muted {
            Some(TEMPORARY)
        } else if volume == 0 {
            Some(ZERO_VOLUME)
        } else {
            None
        }
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Request {
    Call {
        window: String,
        tag: String,
        command: String,
        args: Value,
    },
    Hide {
        window: String,
    },
    Focus {
        window: String,
        focused: bool,
    },
    // Keep preview registration and removal in pipe order, even when a
    // second preview opens before the first window has finished closing.
    #[cfg(target_os = "windows")]
    ClipboardPreview {
        hwnd: Option<isize>,
    },
    Quit,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Message {
    Show {
        window: String,
        payload: Value,
    },
    Hide {
        window: String,
    },
    Destroy {
        window: String,
    },
    Event {
        window: Option<String>,
        name: String,
        payload: Value,
    },
    Reply {
        window: String,
        tag: String,
        result: Result<Value, String>,
    },
    Quit,
}

/// Global event subscriptions shared by both ends of the pipe. Explicitly
/// addressed messages (including native drag and focus events) bypass this.
pub fn subscribed(window: &str, event: &str) -> bool {
    match event {
        "app-settings-changed" => {
            matches!(
                window,
                "main" | "clipboard" | "tray-transfer" | "permission-guide"
            ) || window.starts_with("clipboard-editor-")
        }
        "transfer-state" => matches!(window, "main" | "clipboard" | "tray-transfer"),
        "transfer-progress" => matches!(window, "main" | "tray-transfer"),
        "gaze-calibration-flow" => window.starts_with("gaze-calibration-"),
        "clipboard-continuous-paste-error" => window == "clipboard",
        _ => window == "main",
    }
}

pub fn peer_snapshot(snapshot: &Value) -> Value {
    serde_json::json!({"revision":snapshot["revision"], "peers":snapshot["peers"]})
}

pub fn write(out: &mut impl Write, msg: &impl Serialize) -> io::Result<()> {
    let buf = serde_json::to_vec(msg)?;
    if buf.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversize native UI message",
        ));
    }
    out.write_all(&(buf.len() as u32).to_le_bytes())?;
    out.write_all(&buf)?;
    out.flush()
}

pub fn read<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<T> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid native UI frame",
        ));
    }
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_exact_frames_including_embedded_newlines() {
        let mut out = Vec::new();
        let call = Request::Call {
            window: "clipboard".into(),
            tag: "123".into(),
            command: "clipboard_history".into(),
            args: serde_json::json!({"search":"📋\n文字"}),
        };
        write(&mut out, &call).unwrap();
        write(&mut out, &Request::Quit).unwrap();
        let mut input = out.as_slice();
        assert_eq!(read::<Request>(&mut input).unwrap(), call);
        assert_eq!(read::<Request>(&mut input).unwrap(), Request::Quit);
        assert!(read::<Request>(&mut &[255; 4][..]).is_err());
        assert!(read::<Request>(&mut &out[..6]).is_err());
    }
}
