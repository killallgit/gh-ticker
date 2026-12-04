use std::{
    collections::BTreeMap,
    fmt, io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{io::AsyncReadExt, process::Command};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundMode {
    #[default]
    AllEvents,
    PerEventType,
}

impl fmt::Display for SoundMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AllEvents => "All events",
            Self::PerEventType => "Per event type",
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundPreferences {
    pub enabled: bool,
    pub mode: SoundMode,
    pub global: Option<PathBuf>,
    pub per_type: BTreeMap<String, PathBuf>,
}

impl SoundPreferences {
    pub fn file_for(&self, kind: &str) -> Option<&Path> {
        if !self.enabled {
            return None;
        }
        match self.mode {
            SoundMode::AllEvents => self.global.as_deref(),
            SoundMode::PerEventType => self.per_type.get(kind).map(PathBuf::as_path),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundTarget {
    All,
    Kind(String),
}

// Never include command output or paths in errors surfaced to the UI.
async fn run(mut command: Command, capture: bool) -> io::Result<Vec<u8>> {
    command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(if capture {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|error| io::Error::new(error.kind(), "Could not start sound helper"))?;
    tokio::time::timeout(Duration::from_secs(30), async {
        let mut output = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            stdout
                .take(65_537)
                .read_to_end(&mut output)
                .await
                .map_err(|error| {
                    io::Error::new(error.kind(), "Could not read sound helper response")
                })?;
            if output.len() > 65_536 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Sound helper response too large",
                ));
            }
        }
        let status = child
            .wait()
            .await
            .map_err(|error| io::Error::new(error.kind(), "Could not wait for sound helper"))?;
        if !status.success() {
            return Err(io::Error::other("Sound helper failed"));
        }
        Ok(output)
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Sound helper timed out"))?
}

pub async fn choose_file() -> io::Result<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = Command::new("osascript");
        command.args(["-e", "try\nreturn POSIX path of (choose file with prompt \"Choose a notification sound\")\non error number -128\nreturn \"\"\nend try"]);
        command
    };
    #[cfg(target_os = "windows")]
    let command = {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName System.Windows.Forms; [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); $dialog = New-Object System.Windows.Forms.OpenFileDialog; $dialog.Filter = 'WAV audio (*.wav)|*.wav'; if ($dialog.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::WriteLine($dialog.FileName) }"]);
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Sound file picker is unavailable on this platform",
        ));
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let output = run(command, true).await?;
        let path = String::from_utf8(output).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "Invalid sound picker response")
        })?;
        let path = path.trim_end_matches(['\r', '\n']);
        Ok((!path.is_empty()).then(|| PathBuf::from(path)))
    }
}

pub async fn play(path: &Path) -> io::Result<()> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| io::Error::new(error.kind(), "Could not read sound file"))?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Sound must be a regular file",
        ));
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    #[cfg(target_os = "macos")]
    let supported = matches!(extension.as_str(), "wav" | "aif" | "aiff" | "mp3" | "m4a");
    #[cfg(target_os = "windows")]
    let supported = extension == "wav";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let supported = matches!(extension.as_str(), "wav" | "aif" | "aiff" | "ogg" | "flac");
    if !supported {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported sound file format",
        ));
    }
    // Absolute paths cannot be mistaken for command-line options.
    let path = std::fs::canonicalize(path)
        .map_err(|error| io::Error::new(error.kind(), "Could not resolve sound file"))?;
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = Command::new("afplay");
        command.arg(path);
        command
    };
    #[cfg(target_os = "windows")]
    let command = {
        let mut command = Command::new("powershell.exe");
        command.env("GH_TICKER_SOUND_FILE", path);
        command.args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference = 'Stop'; $player = New-Object System.Media.SoundPlayer; $player.SoundLocation = $env:GH_TICKER_SOUND_FILE; $player.PlaySync(); $player.Dispose()"]);
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let command = {
        let mut command = Command::new("paplay");
        command.arg(path);
        command
    };
    run(command, false).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_disabled_assignments_are_silent() {
        let mut preferences = SoundPreferences::default();
        assert!(!preferences.enabled);
        assert_eq!(preferences.mode, SoundMode::AllEvents);
        assert_eq!(preferences.file_for("PushEvent"), None);
        preferences.global = Some("all.wav".into());
        preferences
            .per_type
            .insert("PushEvent".into(), "push.wav".into());
        for mode in [SoundMode::AllEvents, SoundMode::PerEventType] {
            preferences.mode = mode;
            assert_eq!(preferences.file_for("PushEvent"), None);
        }
    }

    #[test]
    fn modes_select_only_their_own_assignments() {
        let mut preferences = SoundPreferences {
            enabled: true,
            global: Some("all.wav".into()),
            ..Default::default()
        };
        preferences
            .per_type
            .insert("PushEvent".into(), "push.wav".into());
        assert_eq!(
            preferences.file_for("PushEvent"),
            Some(Path::new("all.wav"))
        );
        assert_eq!(
            preferences.file_for("IssuesEvent"),
            Some(Path::new("all.wav"))
        );
        preferences.mode = SoundMode::PerEventType;
        assert_eq!(
            preferences.file_for("PushEvent"),
            Some(Path::new("push.wav"))
        );
        assert_eq!(preferences.file_for("IssuesEvent"), None);
        preferences.mode = SoundMode::AllEvents;
        preferences.global = None;
        assert_eq!(preferences.file_for("PushEvent"), None);
    }

    #[test]
    fn sound_preferences_round_trip_and_default_missing_fields() {
        assert_eq!(
            serde_json::from_str::<SoundPreferences>("{}").unwrap(),
            SoundPreferences::default()
        );
        let preferences = SoundPreferences {
            enabled: true,
            mode: SoundMode::PerEventType,
            global: Some("all.wav".into()),
            per_type: BTreeMap::from([("PushEvent".into(), "push.wav".into())]),
        };
        let json = serde_json::to_string(&preferences).unwrap();
        assert_eq!(
            serde_json::from_str::<SoundPreferences>(&json).unwrap(),
            preferences
        );
        assert_eq!(SoundMode::AllEvents.to_string(), "All events");
        assert_eq!(SoundMode::PerEventType.to_string(), "Per event type");
    }

    #[tokio::test]
    async fn missing_files_are_rejected_without_spawning() {
        let error = play(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/sound.rs/missing.wav"))
            .await
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ));
        assert_eq!(error.to_string(), "Could not read sound file");
    }

    #[tokio::test]
    async fn unsupported_extensions_are_rejected_without_spawning() {
        let error = play(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/sound.rs"))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "Unsupported sound file format");
    }

    #[tokio::test]
    async fn directories_are_rejected_without_spawning() {
        let error = play(&std::env::temp_dir()).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "Sound must be a regular file");
    }
}
