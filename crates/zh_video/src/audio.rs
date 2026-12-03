//! The Bink audio decoder (the DCT variant, mono or stereo, 16 bit output).
//!
//! An audio packet is a u32 (the decoded size in bytes) and then blocks, each starting on a
//! 32 bit boundary. A block is one transform of `frame_len` coefficients per channel
//! (2048 at 44.1 and 48 kHz, 1024 below, 512 below 22.05 kHz): two floats for the first two
//! coefficients, one 8 bit quantiser per critical band, then the rest as runs of fixed width
//! values. After the inverse DCT the first `overlap_len` (one sixteenth of the frame) samples
//! fade from the previous block's tail, and the tail is kept for the next block.

use crate::bits::BitReader;
use crate::tables::{AUDIO_RUN_LENS, CRITICAL_FREQS};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    Unsupported(&'static str),
    Overrun,
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioError::Unsupported(w) => write!(f, "unsupported audio: {w}"),
            AudioError::Overrun => write!(f, "audio packet ran out of data"),
        }
    }
}

impl std::error::Error for AudioError {}

/// An in place radix 2 complex transform with the positive exponent and no scaling.
struct Fft {
    n: usize,
    rev: Vec<usize>,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl Fft {
    fn new(n: usize) -> Fft {
        let bits = n.trailing_zeros();
        let rev = (0..n)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();
        let (cos, sin) = (0..n / 2)
            .map(|k| {
                let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
                (a.cos(), a.sin())
            })
            .unzip();
        Fft { n, rev, cos, sin }
    }

    fn run(&self, re: &mut [f64], im: &mut [f64]) {
        for i in 0..self.n {
            let j = self.rev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= self.n {
            let step = self.n / len;
            for start in (0..self.n).step_by(len) {
                for k in 0..len / 2 {
                    let (wr, wi) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (start + k, start + k + len / 2);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
    }
}

/// `out[n] = sum_k x[k] * cos(pi * (2n + 1) * k / (2N))`, by a transform of size 2N.
struct Dct3 {
    n: usize,
    fft: Fft,
    twiddle: Vec<(f64, f64)>,
}

impl Dct3 {
    fn new(n: usize) -> Dct3 {
        let twiddle = (0..n)
            .map(|k| {
                let a = std::f64::consts::PI * k as f64 / (2 * n) as f64;
                (a.cos(), a.sin())
            })
            .collect();
        Dct3 {
            n,
            fft: Fft::new(2 * n),
            twiddle,
        }
    }

    fn run(&self, x: &mut [f32]) {
        let mut re = vec![0.0f64; 2 * self.n];
        let mut im = vec![0.0f64; 2 * self.n];
        for k in 0..self.n {
            let (c, s) = self.twiddle[k];
            re[k] = x[k] as f64 * c;
            im[k] = x[k] as f64 * s;
        }
        self.fft.run(&mut re, &mut im);
        for (o, v) in x.iter_mut().zip(&re) {
            *o = *v as f32;
        }
    }
}

pub struct AudioDecoder {
    pub channels: usize,
    pub sample_rate: u32,
    frame_len: usize,
    overlap_len: usize,
    bands: Vec<usize>,
    num_bands: usize,
    quant_table: [f32; 96],
    root: f32,
    previous: Vec<Vec<f32>>,
    first: bool,
    dct: Dct3,
}

fn get_float(br: &mut BitReader) -> f32 {
    let power = br.get(5) as i32;
    let mant = br.get(23) as f32;
    let f = mant * (2.0f32).powi(power - 23);
    if br.get1() {
        -f
    } else {
        f
    }
}

impl AudioDecoder {
    pub fn new(sample_rate: u32, flags: u16) -> Result<AudioDecoder, AudioError> {
        if flags & crate::container::AUDIO_FLAG_DCT == 0 {
            return Err(AudioError::Unsupported("the FFT (non DCT) variant"));
        }
        let channels = if flags & crate::container::AUDIO_FLAG_STEREO != 0 {
            2
        } else {
            1
        };
        let bits = if sample_rate < 22050 {
            9
        } else if sample_rate < 44100 {
            10
        } else {
            11
        };
        let frame_len = 1usize << bits;
        let overlap_len = frame_len / 16;
        let root = 2.0 / ((frame_len as f32).sqrt() * 32768.0);
        let quant_table = std::array::from_fn(|i| (i as f32 * 0.152_891_65).exp() * root);
        let half = (sample_rate as u64 + 1) / 2;
        let mut num_bands = 1;
        while num_bands < 25 && half > CRITICAL_FREQS[num_bands - 1] as u64 {
            num_bands += 1;
        }
        let mut bands = vec![0usize; num_bands + 1];
        bands[0] = 1;
        for i in 1..num_bands {
            bands[i] = (CRITICAL_FREQS[i - 1] as u64 * frame_len as u64 / half) as usize / 2;
        }
        bands[num_bands] = frame_len / 2;
        Ok(AudioDecoder {
            channels,
            sample_rate,
            frame_len,
            overlap_len,
            bands,
            num_bands,
            quant_table,
            root,
            previous: vec![vec![0.0; overlap_len]; channels],
            first: true,
            dct: Dct3::new(frame_len),
        })
    }

    /// Samples per channel that one block adds to the output.
    pub fn block_samples(&self) -> usize {
        self.frame_len - self.overlap_len
    }

    /// Forget the overlap (after a seek).
    pub fn reset(&mut self) {
        self.first = true;
        for p in self.previous.iter_mut() {
            p.fill(0.0);
        }
    }

    /// Decode one packet, appending interleaved 16 bit samples to `out`. Returns the size in
    /// bytes the packet says it decodes to.
    pub fn decode_packet(&mut self, pkt: &[u8], out: &mut Vec<i16>) -> Result<u32, AudioError> {
        if pkt.len() < 4 {
            return Ok(0);
        }
        let reported = u32::from_le_bytes(pkt[0..4].try_into().unwrap());
        let mut br = BitReader::new(&pkt[4..]);
        while br.bits_left() >= 32 {
            let chans = self.decode_block(&mut br)?;
            if br.overrun() {
                return Err(AudioError::Overrun);
            }
            let n = self.block_samples();
            for i in 0..n {
                for c in &chans {
                    out.push((c[i] * 32768.0).round().clamp(-32768.0, 32767.0) as i16);
                }
            }
            br.align32();
        }
        Ok(reported)
    }

    fn decode_block(&mut self, br: &mut BitReader) -> Result<Vec<Vec<f32>>, AudioError> {
        br.skip(2);
        let mut chans: Vec<Vec<f32>> = Vec::with_capacity(self.channels);
        for _ in 0..self.channels {
            let mut co = vec![0.0f32; self.frame_len];
            co[0] = get_float(br) * self.root;
            co[1] = get_float(br) * self.root;
            let mut quant = [0.0f32; 26];
            for q in quant.iter_mut().take(self.num_bands) {
                *q = self.quant_table[(br.get(8) as usize).min(95)];
            }
            let mut q = 0.0f32;
            let mut k = 0usize;
            let mut i = 2usize;
            while i < self.frame_len {
                let j = if br.get1() {
                    i + AUDIO_RUN_LENS[br.get(4) as usize] as usize * 8
                } else {
                    i + 8
                };
                let j = j.min(self.frame_len);
                let width = br.get(4);
                if width == 0 {
                    i = j;
                    while self.bands[k] * 2 < i {
                        q = quant[k];
                        k += 1;
                    }
                } else {
                    while i < j {
                        if self.bands[k] * 2 == i {
                            q = quant[k];
                            k += 1;
                        }
                        let c = br.get(width) as f32;
                        co[i] = if c != 0.0 && br.get1() { -q * c } else { q * c };
                        i += 1;
                    }
                }
                if br.overrun() {
                    return Err(AudioError::Overrun);
                }
            }
            co[0] *= 2.0;
            self.dct.run(&mut co);
            chans.push(co);
        }
        let count = self.overlap_len * self.channels;
        for (ch, out) in chans.iter_mut().enumerate() {
            if !self.first {
                for i in 0..self.overlap_len {
                    let j = (ch + i * self.channels) as f32;
                    out[i] =
                        (self.previous[ch][i] * (count as f32 - j) + out[i] * j) / count as f32;
                }
            }
            self.previous[ch].copy_from_slice(&out[self.frame_len - self.overlap_len..]);
        }
        self.first = false;
        Ok(chans)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dct3_matches_the_direct_sum() {
        let n = 16;
        let x: Vec<f32> = (0..n).map(|i| ((i * 7 + 3) % 11) as f32 - 5.0).collect();
        let mut fast = x.clone();
        Dct3::new(n).run(&mut fast);
        for t in 0..n {
            let direct: f64 = (0..n)
                .map(|k| {
                    x[k] as f64
                        * (std::f64::consts::PI * (2 * t + 1) as f64 * k as f64 / (2 * n) as f64)
                            .cos()
                })
                .sum();
            assert!(
                (direct - fast[t] as f64).abs() < 1e-4,
                "{t}: {direct} {}",
                fast[t]
            );
        }
    }

    #[test]
    fn band_layout_for_44k() {
        let d = AudioDecoder::new(44100, 0x7000).unwrap();
        assert_eq!((d.frame_len, d.overlap_len, d.channels), (2048, 128, 2));
        assert_eq!(d.num_bands, 25);
        assert_eq!(d.bands[0], 1);
        assert_eq!(*d.bands.last().unwrap(), 1024);
        assert!(d.bands.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(d.block_samples(), 1920);
    }

    #[test]
    fn an_empty_block_decodes_to_silence() {
        let mut d = AudioDecoder::new(22050, crate::container::AUDIO_FLAG_DCT).unwrap();
        // zero floats, zero quantisers, and all runs of width 0
        // 884 bits: 2, two floats, 23 quantisers, 128 runs of (flag, width) = 28 words
        let pkt = vec![0u8; 4 + 4 * 28];
        let mut out = Vec::new();
        d.decode_packet(&pkt, &mut out).unwrap();
        assert!(!out.is_empty() && out.iter().all(|&s| s == 0));
    }

    #[test]
    fn the_non_dct_variant_is_refused() {
        assert!(AudioDecoder::new(44100, 0x4000).is_err());
    }
}
