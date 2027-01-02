use super::*;
use gstreamer::glib;
use std::sync::atomic::AtomicUsize;

pub const WAVEFORM_BARS: usize = 120;
pub const WAVEFORM_MAX_PEAK: u8 = 100;
pub const WAVEFORM_MIN_BAR_FRAC: f32 = 0.08;
pub const MAX_WAVEFORM_AUDIO_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_WAVEFORM_PREVIEW_BYTES: usize = 5 * 1024 * 1024;

const DECODE_SAMPLE_RATE: i32 = 8_000;
const MAX_DECODE_SAMPLES: usize = 12_000_000;
const DECODE_TIMEOUT: Duration = Duration::from_secs(30);

pub fn valid_peaks(peaks: &[u8]) -> bool {
    peaks.len() == WAVEFORM_BARS && peaks.iter().all(|&p| p <= WAVEFORM_MAX_PEAK)
}

pub fn extract_peaks(samples: &[f32], bar_count: usize) -> Vec<u8> {
    let len = samples.len();
    if bar_count == 0 || len == 0 {
        return Vec::new();
    }

    let mut raw = vec![0.0_f64; bar_count];
    for (i, slot) in raw.iter_mut().enumerate() {
        let start = (i * len) / bar_count;
        let end = (((i + 1) * len) / bar_count).max(start + 1).min(len);
        let step = ((end - start) / 1500).max(1);

        let mut sum_sq = 0.0_f64;
        let mut count = 0_usize;
        let mut max_abs = 0.0_f64;

        for &sample in samples[start..end].iter().step_by(step) {
            if !sample.is_finite() {
                continue;
            }
            let s = f64::from(sample);
            let abs = s.abs();
            if abs > max_abs {
                max_abs = abs;
            }
            sum_sq += s * s;
            count += 1;
        }

        let rms = if count > 0 {
            (sum_sq / count as f64).sqrt()
        } else {
            0.0
        };
        *slot = rms * 0.75 + max_abs * 0.25;
    }

    let mut sorted = raw.clone();
    sorted.sort_by(f64::total_cmp);
    let lo_idx = (((bar_count - 1) as f64) * 0.05).floor() as usize;
    let hi_idx = (((bar_count - 1) as f64) * 0.98).floor() as usize;
    let lo = sorted[lo_idx];
    let hi = sorted[hi_idx];
    if hi <= 1e-6 {
        return vec![0_u8; bar_count];
    }

    let floor = (lo * 0.65).min(hi * 0.5);
    let span = (hi - floor).max(hi * 0.25).max(1e-6);
    let max_peak = f64::from(WAVEFORM_MAX_PEAK);

    raw.into_iter()
        .map(|value| {
            if value <= 1e-5 {
                return 0_u8;
            }
            let norm = ((value - floor) / span).clamp(0.0, 1.0);
            (norm.powf(0.85) * max_peak).round().clamp(0.0, max_peak) as u8
        })
        .collect()
}

pub fn resample_peaks(peaks: &[u8], target_count: usize) -> Vec<u8> {
    if peaks.is_empty() || target_count == 0 {
        return Vec::new();
    }
    let clamp = |v: f64| -> u8 {
        if !v.is_finite() {
            0
        } else {
            v.round().clamp(0.0, f64::from(WAVEFORM_MAX_PEAK)) as u8
        }
    };
    if target_count == peaks.len() {
        return peaks.iter().map(|&p| p.min(WAVEFORM_MAX_PEAK)).collect();
    }
    if target_count < peaks.len() {
        let mut out = Vec::with_capacity(target_count);
        for i in 0..target_count {
            let start = (i * peaks.len()) / target_count;
            let end = (((i + 1) * peaks.len()) / target_count)
                .max(start + 1)
                .min(peaks.len());
            let mut sum = 0_u64;
            let mut max = 0_u8;
            for &raw in &peaks[start..end] {
                let peak = raw.min(WAVEFORM_MAX_PEAK);
                if peak > max {
                    max = peak;
                }
                sum += u64::from(peak);
            }
            let avg = sum as f64 / (end - start) as f64;
            out.push(clamp(0.6 * f64::from(max) + 0.4 * avg));
        }
        return out;
    }
    if peaks.len() == 1 {
        return vec![peaks[0].min(WAVEFORM_MAX_PEAK); target_count];
    }
    let mut out = Vec::with_capacity(target_count);
    for i in 0..target_count {
        let pos = (i * (peaks.len() - 1)) as f64 / (target_count - 1) as f64;
        let lo = pos.floor() as usize;
        let hi = (pos.ceil() as usize).min(peaks.len() - 1);
        let frac = pos - lo as f64;
        let lo_val = f64::from(peaks[lo].min(WAVEFORM_MAX_PEAK));
        let hi_val = f64::from(peaks[hi].min(WAVEFORM_MAX_PEAK));
        out.push(clamp(lo_val * (1.0 - frac) + hi_val * frac));
    }
    out
}

struct Collected {
    samples: Vec<f32>,
    most: usize,
    every: usize,
    seen: usize,
}

impl Collected {
    fn new(most: usize) -> Collected {
        Collected {
            samples: Vec::new(),
            most,
            every: 1,
            seen: 0,
        }
    }

    // Long audio is thinned out evenly when it fills up, so the samples always span all of it.
    fn push(&mut self, sample: f32) {
        if self.seen.is_multiple_of(self.every) {
            if self.samples.len() >= self.most {
                let mut at = 0;
                self.samples.retain(|_| {
                    at += 1;
                    at % 2 == 1
                });
                self.every *= 2;
            }
            if self.seen.is_multiple_of(self.every) {
                self.samples.push(sample);
            }
        }
        self.seen += 1;
    }
}

pub fn decode_audio_peaks(audio_bytes: Vec<u8>, cancel: Arc<AtomicBool>) -> Option<Vec<u8>> {
    if audio_bytes.is_empty() || cancel.load(Ordering::Relaxed) {
        return None;
    }
    gst::init().ok()?;

    let pipeline = gst::Pipeline::new();
    let appsrc = gst::ElementFactory::make("appsrc").build().ok()?;
    let decodebin = gst::ElementFactory::make("decodebin").build().ok()?;
    let convert = gst::ElementFactory::make("audioconvert").build().ok()?;
    let resample = gst::ElementFactory::make("audioresample").build().ok()?;
    let capsfilter = gst::ElementFactory::make("capsfilter").build().ok()?;
    let sink = gst::ElementFactory::make("fakesink").build().ok()?;

    appsrc.set_property_from_str("stream-type", "random-access");
    appsrc.set_property("format", gst::Format::Bytes);
    appsrc.set_property("size", audio_bytes.len() as i64);

    let caps = gst::Caps::builder("audio/x-raw")
        .field("format", "F32LE")
        .field("channels", 1_i32)
        .field("rate", DECODE_SAMPLE_RATE)
        .build();
    capsfilter.set_property("caps", &caps);
    sink.set_property("sync", false);

    pipeline
        .add_many([&appsrc, &decodebin, &convert, &resample, &capsfilter, &sink])
        .ok()?;
    gst::Element::link_many([&appsrc, &decodebin]).ok()?;
    gst::Element::link_many([&convert, &resample, &capsfilter, &sink]).ok()?;

    let data = Arc::new(audio_bytes);
    let cursor = Arc::new(AtomicUsize::new(0));

    {
        let data = Arc::clone(&data);
        let cursor = Arc::clone(&cursor);
        let cancel = Arc::clone(&cancel);
        appsrc.connect("need-data", false, move |values| {
            let Ok(src) = values[0].get::<gst::Element>() else {
                return None;
            };
            if cancel.load(Ordering::Relaxed) {
                let _ = src.emit_by_name::<gst::FlowReturn>("end-of-stream", &[]);
                return None;
            }
            let pos = cursor.load(Ordering::SeqCst);
            if pos >= data.len() {
                let _ = src.emit_by_name::<gst::FlowReturn>("end-of-stream", &[]);
                return None;
            }
            let req = values
                .get(1)
                .and_then(|v| v.get::<u32>().ok())
                .unwrap_or(64 * 1024) as usize;
            let len = req.clamp(4096, 256 * 1024);
            let end = (pos + len).min(data.len());
            cursor.store(end, Ordering::SeqCst);

            let mut buf = gst::Buffer::from_slice(data[pos..end].to_vec());
            if let Some(buf_mut) = buf.get_mut() {
                buf_mut.set_offset(pos as u64);
                buf_mut.set_offset_end(end as u64);
            }
            let _ = src.emit_by_name::<gst::FlowReturn>("push-buffer", &[&buf]);
            None
        });
    }

    {
        let data_len = data.len();
        let cursor = Arc::clone(&cursor);
        appsrc.connect("seek-data", false, move |values| {
            let offset = values
                .get(1)
                .and_then(|v| v.get::<u64>().ok())
                .unwrap_or(u64::MAX) as usize;
            if offset <= data_len {
                cursor.store(offset, Ordering::SeqCst);
                Some(glib::Value::from(true))
            } else {
                Some(glib::Value::from(false))
            }
        });
    }

    let pipeline_weak = pipeline.downgrade();
    let convert_weak = convert.downgrade();
    decodebin.connect_pad_added(move |_src, pad| {
        let Some(pipeline) = pipeline_weak.upgrade() else {
            return;
        };
        let is_audio = pad
            .current_caps()
            .or_else(|| Some(pad.query_caps(None)))
            .and_then(|caps| caps.structure(0).map(|s| s.name().starts_with("audio/")))
            .unwrap_or(false);

        if is_audio
            && let Some(convert) = convert_weak.upgrade()
            && let Some(sink_pad) = convert.static_pad("sink")
            && !sink_pad.is_linked()
            && pad.link(&sink_pad).is_ok()
        {
            return;
        }

        if let Ok(dummy) = gst::ElementFactory::make("fakesink").build() {
            dummy.set_property("sync", false);
            if pipeline.add(&dummy).is_ok() {
                let _ = dummy.sync_state_with_parent();
                if let Some(dummy_sink) = dummy.static_pad("sink") {
                    let _ = pad.link(&dummy_sink);
                }
            }
        }
    });

    let samples = Arc::new(Mutex::new(Collected::new(MAX_DECODE_SAMPLES)));
    let sink_pad = sink.static_pad("sink")?;
    {
        let samples = Arc::clone(&samples);
        let cancel = Arc::clone(&cancel);
        sink_pad.add_probe(gst::PadProbeType::BUFFER, move |_pad, info| {
            if cancel.load(Ordering::Relaxed) {
                return gst::PadProbeReturn::Ok;
            }
            if let Some(gst::PadProbeData::Buffer(ref buf)) = info.data
                && let Ok(map) = buf.map_readable()
            {
                let mut guard = samples.locked();
                for &chunk in map.as_chunks::<4>().0 {
                    guard.push(f32::from_le_bytes(chunk));
                }
            }
            gst::PadProbeReturn::Ok
        });
    }

    if pipeline.set_state(gst::State::Playing).is_err() {
        let _ = pipeline.set_state(gst::State::Null);
        return None;
    }

    let bus = pipeline.bus();
    let started = Instant::now();
    let mut succeeded = false;
    while !cancel.load(Ordering::Relaxed) && started.elapsed() < DECODE_TIMEOUT {
        let Some(ref b) = bus else {
            break;
        };
        if let Some(msg) = b.timed_pop(Some(gst::ClockTime::from_mseconds(50))) {
            match msg.view() {
                gst::MessageView::Eos(_) => {
                    succeeded = true;
                    break;
                }
                gst::MessageView::Error(_) => break,
                _ => {}
            }
        }
    }

    let _ = pipeline.set_state(gst::State::Null);
    drop(pipeline);

    if !succeeded || cancel.load(Ordering::Relaxed) {
        return None;
    }

    let extracted = {
        let guard = samples.locked();
        extract_peaks(&guard.samples, WAVEFORM_BARS)
    };
    valid_peaks(&extracted).then_some(extracted)
}

#[cfg(test)]
mod waveform_tests {
    use super::*;

    fn synthetic_wav(quiet_samples: usize, loud_samples: usize) -> Vec<u8> {
        let sample_rate = 8_000_u32;
        let total = quiet_samples + loud_samples;
        let data_bytes = (total * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());

        for i in 0..quiet_samples {
            let phase = i as f32 * 0.15;
            let v = (phase.sin() * 1_500.0) as i16;
            wav.extend_from_slice(&v.to_le_bytes());
        }
        for i in 0..loud_samples {
            let phase = i as f32 * 0.15;
            let v = (phase.sin() * 28_000.0) as i16;
            wav.extend_from_slice(&v.to_le_bytes());
        }
        wav
    }

    #[test]
    fn extract_peaks_handles_quiet_loud_silence_and_empty() {
        assert!(extract_peaks(&[], WAVEFORM_BARS).is_empty());
        assert!(extract_peaks(&[0.5; 100], 0).is_empty());

        let silent = extract_peaks(&vec![0.0_f32; 4_000], WAVEFORM_BARS);
        assert_eq!(silent.len(), WAVEFORM_BARS);
        assert!(silent.iter().all(|&p| p == 0));

        let mut signal = vec![0.05_f32; 6_000];
        signal.extend(vec![0.9_f32; 6_000]);
        let peaks = extract_peaks(&signal, WAVEFORM_BARS);
        assert!(valid_peaks(&peaks));
        let first_half_avg: u32 = peaks[..60].iter().map(|&p| u32::from(p)).sum::<u32>() / 60;
        let second_half_avg: u32 = peaks[60..].iter().map(|&p| u32::from(p)).sum::<u32>() / 60;
        assert!(
            second_half_avg > first_half_avg,
            "second half ({second_half_avg}) should be louder than first ({first_half_avg})"
        );
    }

    #[test]
    fn resample_peaks_preserves_identity_downsamples_upsamples_and_clamps() {
        let peaks: Vec<u8> = (0..120).map(|i| (i % 101) as u8).collect();
        assert_eq!(resample_peaks(&peaks, 120), peaks);

        let down = resample_peaks(&peaks, 40);
        assert_eq!(down.len(), 40);
        assert!(down.iter().all(|&p| p <= WAVEFORM_MAX_PEAK));

        let up = resample_peaks(&[0, 200], 5);
        assert_eq!(up, vec![0, 25, 50, 75, 100]);
    }

    #[test]
    fn decode_audio_peaks_decodes_synthetic_wav() {
        if gst::init().is_err()
            || [
                "appsrc",
                "decodebin",
                "wavparse",
                "audioconvert",
                "audioresample",
                "capsfilter",
                "fakesink",
            ]
            .iter()
            .any(|name| gst::ElementFactory::find(name).is_none())
        {
            return;
        }
        let wav = synthetic_wav(8_000, 8_000);
        let peaks = decode_audio_peaks(wav, Arc::new(AtomicBool::new(false)))
            .expect("synthetic WAV should decode into peaks");
        assert!(valid_peaks(&peaks));
        let first_half_avg: u32 = peaks[..55].iter().map(|&p| u32::from(p)).sum::<u32>() / 55;
        let second_half_avg: u32 = peaks[65..].iter().map(|&p| u32::from(p)).sum::<u32>() / 55;
        assert!(
            second_half_avg > first_half_avg,
            "decoded second half ({second_half_avg}) should exceed first ({first_half_avg})"
        );
    }

    #[test]
    fn long_audio_is_thinned_out_instead_of_cut_off() {
        let mut collected = Collected::new(8);
        for at in 0..100 {
            collected.push(at as f32);
        }
        assert_eq!(collected.samples, [0.0, 16.0, 32.0, 48.0, 64.0, 80.0, 96.0]);
    }

    #[test]
    fn decode_audio_peaks_respects_cancel_and_rejects_garbage() {
        let wav = synthetic_wav(4_000, 4_000);
        assert!(decode_audio_peaks(wav, Arc::new(AtomicBool::new(true))).is_none());
        assert!(decode_audio_peaks(Vec::new(), Arc::new(AtomicBool::new(false))).is_none());
        assert!(
            decode_audio_peaks(
                b"not valid audio data".to_vec(),
                Arc::new(AtomicBool::new(false))
            )
            .is_none()
        );
    }
}
