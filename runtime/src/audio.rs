use std::io::Cursor;

pub const INPUT_RATE: u32 = 16_000;
pub const OUTPUT_RATE: u32 = 24_000;
pub const MAX_AUDIO_SECS: u32 = 30;
const MAX_OUTPUT_SAMPLES: usize = OUTPUT_RATE as usize * 120;

pub fn decode_wav(bytes: &[u8]) -> Result<Vec<f32>, &'static str> {
    let mut wav =
        hound::WavReader::new(Cursor::new(bytes)).map_err(|_| "File must be valid PCM WAV")?;
    let format = wav.spec();
    if format.channels != 1
        || format.sample_rate != INPUT_RATE
        || format.bits_per_sample != 16
        || format.sample_format != hound::SampleFormat::Int
    {
        return Err("WAV must use mono 16 kHz signed 16-bit PCM");
    }
    if wav.duration() == 0 || wav.duration() > INPUT_RATE * MAX_AUDIO_SECS {
        return Err("Audio must be non-empty and at most 30 seconds long");
    }
    wav.samples::<i16>()
        .map(|sample| sample.map(|value| f32::from(value) / 32768.0))
        .collect::<Result<_, _>>()
        .map_err(|_| "WAV sample data is truncated or invalid")
}

pub fn encode_speech(samples: Vec<f32>, wav: bool) -> Result<Vec<u8>, &'static str> {
    if samples.is_empty()
        || samples.len() > MAX_OUTPUT_SAMPLES
        || samples.iter().any(|s| !s.is_finite())
    {
        return Err("Speech provider returned invalid audio");
    }
    let quantize = |sample: f32| (sample.clamp(-1.0, 1.0) * 32768.0).round() as i16;
    if wav {
        let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
        let mut writer = hound::WavWriter::new(
            Cursor::new(&mut bytes),
            hound::WavSpec {
                channels: 1,
                sample_rate: OUTPUT_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .map_err(|_| "Writing WAV header failed")?;
        for sample in samples {
            writer
                .write_sample(quantize(sample))
                .map_err(|_| "Writing WAV samples failed")?;
        }
        writer.finalize().map_err(|_| "Finalizing WAV failed")?;
        Ok(bytes)
    } else {
        Ok(samples
            .into_iter()
            .flat_map(|s| quantize(s).to_le_bytes())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_pcm_and_wav_with_clipping() {
        let samples = vec![-1.5, -0.5, 0.0, 0.5, 1.5];
        let expected = [-32768_i16, -16384, 0, 16384, 32767];
        let pcm = encode_speech(samples.clone(), false).unwrap();
        assert_eq!(
            pcm,
            expected
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect::<Vec<_>>()
        );
        let bytes = encode_speech(samples, true).unwrap();
        let mut wav = hound::WavReader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(wav.spec().sample_rate, OUTPUT_RATE);
        assert_eq!(
            wav.samples::<i16>().map(Result::unwrap).collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn rejects_nonfinite_output_and_wrong_input_rate() {
        assert!(encode_speech(vec![f32::NAN], true).is_err());
        assert!(decode_wav(&encode_speech(vec![0.0], true).unwrap()).is_err());
    }
}
