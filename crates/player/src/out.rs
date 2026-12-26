//! The way to the loudspeakers, on each system by its own means.

use std::sync::mpsc::{Receiver, Sender};

/// Gives samples whenever they are wanted, so many a second.
pub(crate) trait Fill: FnMut(&mut [[f32; 2]], u32) + Send + 'static {}

impl<T: FnMut(&mut [[f32; 2]], u32) + Send + 'static> Fill for T {}

/// Plays until `ends` has no other end any more. Says once whether there is a way at all.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn play(mut fill: impl Fill, tell: &Sender<Result<(), String>>, ends: &Receiver<()>) {
    use pulseaudio::protocol::{self, SampleFormat, SampleSpec, stream::BufferAttr};
    use pulseaudio::{AsPlaybackSource, Client};
    /// Bytes of a sample for both sides, and those that the server keeps: 40 ms.
    const SIZE: usize = 8;
    const KEPT: u32 = crate::RATE / 25 * SIZE as u32;

    let mut room: Vec<[f32; 2]> = Vec::new();
    let source = move |out: &mut [u8]| {
        room.resize(out.len() / SIZE, [0.0; 2]);
        fill(&mut room, crate::RATE);
        for (to, from) in out.chunks_exact_mut(4).zip(room.iter().flatten()) {
            to.copy_from_slice(&from.to_le_bytes());
        }
        room.len() * SIZE
    };
    let params = protocol::PlaybackStreamParams {
        sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: crate::RATE },
        channel_map: protocol::ChannelMap::stereo(),
        cvolume: Some(protocol::ChannelVolume::norm(2)),
        sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
        buffer_attr: BufferAttr {
            max_length: u32::MAX,
            target_length: KEPT,
            pre_buffering: u32::MAX,
            minimum_request_length: u32::MAX,
            fragment_size: u32::MAX,
        },
        ..Default::default()
    };
    let open = || {
        let client = Client::from_env(c"Falkonda")?;
        let stream = pollster::block_on(client.create_playback_stream(params, source.as_playback_source()))?;
        Ok::<_, pulseaudio::ClientError>((client, stream))
    };
    match open() {
        Ok(_kept) => {
            drop(tell.send(Ok(())));
            // Only its end matters.
            let _ = ends.recv();
        }
        Err(pulseaudio::ClientError::ServerUnavailable) => drop(tell.send(Err("no sound server is running".into()))),
        Err(why) => drop(tell.send(Err(format!("its sound server refused ({why})")))),
    }
}

/// The same, by the ways of Windows and macOS.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn play(mut fill: impl Fill, tell: &Sender<Result<(), String>>, ends: &Receiver<()>) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let open = || {
        let device = cpal::default_host().default_output_device().ok_or("no loudspeaker was found")?;
        let own = device.default_output_config().map_err(|e| e.to_string())?;
        if own.sample_format() != cpal::SampleFormat::F32 {
            return Err(format!("sound as {} isn't known here", own.sample_format()));
        }
        let config = cpal::StreamConfig::from(own);
        let (sides, rate) = (usize::from(config.channels), config.sample_rate);
        let mut room: Vec<[f32; 2]> = Vec::new();
        let source = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
            room.resize(out.len() / sides, [0.0; 2]);
            fill(&mut room, rate);
            for (to, from) in out.chunks_exact_mut(sides).zip(&room) {
                to.fill(0.0);
                match to {
                    [one] => *one = (from[0] + from[1]) / 2.0,
                    [left, right, ..] => (*left, *right) = (from[0], from[1]),
                    [] => {}
                }
            }
        };
        let stream = device.build_output_stream(config, source, |_| {}, None).map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(stream)
    };
    match open() {
        Ok(_kept) => {
            drop(tell.send(Ok(())));
            // Only its end matters.
            let _ = ends.recv();
        }
        Err(why) => drop(tell.send(Err(why))),
    }
}
