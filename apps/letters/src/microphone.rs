//! The microphones of this computer, and what one of them hears.
//!
//! The system is only asked for one once the person dictates or has the setup window open: naming them can make
//! it ask whether Letters may listen.

use letters_ui::Microphone;

#[cfg(any(windows, target_os = "macos"))]
use self::native as system;
#[cfg(not(any(windows, target_os = "macos")))]
use self::pulse as system;

/// Why nothing can be heard, in a sentence for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deaf {
    /// There is no microphone, or no sound on this computer at all.
    None,
    /// The one the person picked is not there.
    Gone,
    /// The person or their administrator does not let Letters use it.
    Denied,
    /// It stopped, or did not start.
    Failed,
}

impl std::fmt::Display for Deaf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "Letters found no microphone on this computer.",
            Self::Gone => "The microphone you chose for dictation is not connected.",
            Self::Denied => "Letters may not use the microphone. Allow it in your system\u{2019}s privacy settings.",
            Self::Failed => "The microphone stopped working. Connect it again, or choose another one.",
        })
    }
}

/// What a microphone that is on hands over, from a thread of the system's.
pub enum Caught {
    /// One channel, at the rate that [`Recording::rate`] says.
    Sound(Vec<f32>),
    Stopped(Deaf),
}

/// A microphone that is on until this is dropped.
pub struct Recording {
    pub rate: u32,
    _on: system::On,
}

/// The microphones there are, without the system's own choice among them.
pub fn list() -> Vec<Microphone> {
    system::list().unwrap_or_else(|deaf| {
        eprintln!("letters: the microphones could not be listed: {deaf}");
        Vec::new()
    })
}

/// Turns the microphone of this `id` on, or the system's own choice.
pub fn record(id: Option<&str>, takes: impl Fn(Caught) + Send + Sync + 'static) -> Result<Recording, Deaf> {
    let (rate, on) = system::record(id, takes)?;
    Ok(Recording { rate, _on: on })
}

/// PulseAudio, or what speaks its protocol, as PipeWire does.
#[cfg(not(any(windows, target_os = "macos")))]
mod pulse {
    use std::ffi::CString;

    use letters_speech::RATE;
    use letters_ui::Microphone;
    use pollster::block_on;
    use pulseaudio::protocol::stream::BufferAttr;
    use pulseaudio::protocol::{
        ChannelMap, DEFAULT_SOURCE, PulseError, RecordStreamParams, SampleFormat, SampleSpec, SourceInfo,
    };
    use pulseaudio::{Client, ClientError, RecordStream};

    use super::{Caught, Deaf};

    /// The connection ends with the client, and the recording with the stream.
    pub struct On(#[expect(dead_code, reason = "held for as long as it records")] (RecordStream, Client));

    /// Says that the sound stopped when it is let go, which is all that is heard of a server that is gone.
    struct Ends<T: Fn(Caught)>(T);

    impl<T: Fn(Caught)> Drop for Ends<T> {
        fn drop(&mut self) {
            (self.0)(Caught::Stopped(Deaf::Failed));
        }
    }

    fn deaf(error: ClientError) -> Deaf {
        eprintln!("letters: the sound server answered: {error}");
        match error {
            ClientError::ServerUnavailable | ClientError::Io(_) => Deaf::None,
            ClientError::ServerError(PulseError::AccessDenied) => Deaf::Denied,
            ClientError::ServerError(PulseError::NoEntity) => Deaf::Gone,
            _ => Deaf::Failed,
        }
    }

    fn client() -> Result<Client, Deaf> {
        Client::from_env(c"Letters").map_err(deaf)
    }

    /// Whether it hears what is said, and not what the computer itself plays.
    fn listens(source: &SourceInfo) -> bool {
        source.monitor_of_sink_index.is_none()
    }

    pub fn list() -> Result<Vec<Microphone>, Deaf> {
        let sources = block_on(client()?.list_sources()).map_err(deaf)?;
        let microphone = |source: SourceInfo| {
            let id = source.name.to_string_lossy().into_owned();
            let name = source.description.map(|name| name.to_string_lossy().into_owned());
            Microphone { name: name.unwrap_or_else(|| id.clone()), id }
        };
        Ok(sources.into_iter().filter(listens).map(microphone).collect())
    }

    pub fn record(id: Option<&str>, takes: impl Fn(Caught) + Send + Sync + 'static) -> Result<(u32, On), Deaf> {
        let client = client()?;
        let name = id.and_then(|id| CString::new(id).ok()).unwrap_or_else(|| DEFAULT_SOURCE.to_owned());
        let none = if id.is_some() { Deaf::Gone } else { Deaf::None };
        let source = block_on(client.source_info_by_name(name)).map_err(|error| match deaf(error) {
            Deaf::Gone => none,
            other => other,
        })?;
        // A computer without a microphone offers what it plays itself.
        if id.is_none() && !listens(&source) {
            return Err(Deaf::None);
        }
        let params = RecordStreamParams {
            source_index: Some(source.index),
            // The server turns whatever the microphone gives into this.
            sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 1, sample_rate: RATE as u32 },
            channel_map: ChannelMap::mono(),
            // The bars follow the voice, so the sound comes in small parts: 20 ms each.
            buffer_attr: BufferAttr { fragment_size: RATE as u32 / 50 * 4, ..Default::default() },
            flags: pulseaudio::protocol::stream::StreamFlags { adjust_latency: true, ..Default::default() },
            ..Default::default()
        };
        let ends = Ends(takes);
        let sound = move |bytes: &[u8]| {
            let (samples, _) = bytes.as_chunks::<4>();
            (ends.0)(Caught::Sound(samples.iter().map(|sample| f32::from_le_bytes(*sample)).collect()));
        };
        let stream = block_on(client.create_record_stream(params, sound)).map_err(deaf)?;
        Ok((RATE as u32, On((stream, client))))
    }
}

/// Core Audio and WASAPI.
#[cfg(any(windows, target_os = "macos"))]
mod native {
    use std::sync::Arc;

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{Device, Error, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
    use letters_ui::Microphone;

    use super::{Caught, Deaf};

    pub struct On(#[expect(dead_code, reason = "held for as long as it records")] Stream);

    fn deaf(error: &Error) -> Deaf {
        eprintln!("letters: the system's sound answered: {error}");
        match error.kind() {
            ErrorKind::PermissionDenied => Deaf::Denied,
            ErrorKind::HostUnavailable => Deaf::None,
            ErrorKind::DeviceNotAvailable => Deaf::Gone,
            _ => Deaf::Failed,
        }
    }

    pub fn list() -> Result<Vec<Microphone>, Deaf> {
        let devices = cpal::default_host().input_devices().map_err(|error| deaf(&error))?;
        let microphone = |device: Device| {
            let id = device.id().ok()?.to_string();
            let name = device.description().map_or_else(|_| id.clone(), |said| said.name().to_owned());
            Some(Microphone { id, name })
        };
        Ok(devices.filter_map(microphone).collect())
    }

    pub fn record(id: Option<&str>, takes: impl Fn(Caught) + Send + Sync + 'static) -> Result<(u32, On), Deaf> {
        let host = cpal::default_host();
        let device = match id {
            Some(id) => id.parse().ok().and_then(|id| host.device_by_id(&id)).ok_or(Deaf::Gone)?,
            None => host.default_input_device().ok_or(Deaf::None)?,
        };
        let config = device.default_input_config().map_err(|error| deaf(&error))?;
        let (format, config) = (config.sample_format(), StreamConfig::from(config));
        let rate = config.sample_rate;
        let takes = Arc::new(takes);
        let stream = match format {
            SampleFormat::I8 => start::<i8>(&device, config, takes),
            SampleFormat::I16 => start::<i16>(&device, config, takes),
            SampleFormat::I24 => start::<cpal::I24>(&device, config, takes),
            SampleFormat::I32 => start::<i32>(&device, config, takes),
            SampleFormat::F32 => start::<f32>(&device, config, takes),
            other => {
                eprintln!("letters: a microphone that gives {other} is not understood");
                return Err(Deaf::Failed);
            }
        };
        let stream = stream.map_err(|error| deaf(&error))?;
        stream.play().map_err(|error| deaf(&error))?;
        Ok((rate, On(stream)))
    }

    fn start<T: SizedSample>(
        device: &Device,
        config: StreamConfig,
        takes: Arc<impl Fn(Caught) + Send + Sync + 'static>,
    ) -> Result<Stream, Error>
    where
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels.max(1));
        let hears = takes.clone();
        let sound = move |samples: &[T], _: &cpal::InputCallbackInfo| {
            // A voice is in one of the channels or in all of them.
            let one = |frame: &[T]| frame.iter().map(|&sample| f32::from_sample_(sample)).sum::<f32>();
            hears(Caught::Sound(samples.chunks_exact(channels).map(|frame| one(frame) / channels as f32).collect()));
        };
        let stopped = move |error: Error| match error.kind() {
            // It goes on, with a few samples lost or through another device.
            ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => {}
            _ => takes(Caught::Stopped(match deaf(&error) {
                Deaf::Gone => Deaf::Failed,
                other => other,
            })),
        };
        device.build_input_stream(config, sound, stopped, None)
    }
}
