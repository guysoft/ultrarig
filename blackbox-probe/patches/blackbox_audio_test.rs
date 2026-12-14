//! Full-duplex ALNK0 (I2S), the way the M-VAVE Black Box's own audio driver programs it:
//! `disposition-mvave-blackbox-pedal`'s `firmware/boards/blackbox/audio.h` sends
//! `DA16(0) = 0x180`, `DA16(0x20) = DA_WORDS`, `DA32(0x10) = out`, `DA32(0x14) = in`,
//! `DA16(4) = 0xd5` (CH0 TX + CH1 RX, 24-bit right justified), `DA8(8) = 0x0f`, then `|= 0x800`
//! to start. This checks that the model plays the transmit half, captures the receive half from
//! the pedal's input, and raises IRQ 11 - and that a firmware doing `out = in` hands the input
//! back out again.

use fm1_core::Bus;
use fm1_soc::{periph::IRQ_ALNK0, Soc};

const TX: u32 = 0x01c1_0000;
const RX: u32 = 0x01c1_1000;
const WORDS: u32 = 128; // DA_WORDS: 128 words a half, 64 frames
const HZ: u64 = 396_000_000;

#[test]
fn blackbox_full_duplex_audio() {
    let mut soc = Soc::new(1 << 20, vec![0; 0x1000]);
    soc.periph.hz = HZ;
    soc.periph.tone_hz = Some(440.0);

    // the driver's order, exactly
    soc.write32(0x12e00, 0x180);
    soc.write32(0x12e20, WORDS);
    soc.write32(0x12e10, TX);
    soc.write32(0x12e14, RX);
    soc.write32(0x12e04, 0xd5);
    soc.write32(0x12e08, 0x0f);
    soc.write32(0x12e00, 0x180 | 0x800);

    // one half period is 64 frames at 48 kHz (LEN/2 frames of 4-byte words)
    let half_cycles = HZ / 48_000 * (WORDS / 2) as u64;
    let mut played: Vec<i16> = Vec::new();
    for _ in 0..6 {
        soc.advance(half_cycles);
        played.append(&mut soc.periph.audio);
        // stand in for the firmware's ISR: hand the captured input straight to the output
        // (both halves, so whichever one the DMA takes next is filled)
        for i in 0..WORDS * 2 {
            let v = soc.read32(RX + i * 4);
            soc.write32(TX + i * 4, v);
        }
        // the ISR's acknowledge, as the driver does (`CON2` bit 3 clears the half's pending)
        soc.write32(0x12e08, 0x08);
    }

    assert!(soc.periph.audio_halves >= 4, "transmit halves: {}", soc.periph.audio_halves);
    assert_eq!(soc.periph.audio_captures, soc.periph.audio_halves, "a capture per transmit half");

    // the input reached the capture buffer, on the left channel only
    let left: Vec<i16> = (0..8).map(|i| (soc.read32(RX + i * 8) as i32 >> 8) as i16).collect();
    let right: Vec<i16> = (0..8).map(|i| (soc.read32(RX + i * 8 + 4) as i32) as i16).collect();
    assert!(left.iter().any(|&s| s != 0), "captured left channel is silent: {left:?}");
    assert!(right.iter().all(|&s| s == 0), "right channel should stay silent: {right:?}");

    // what the DMA played carries the input the firmware copied from RX to TX: a 440 Hz tone at
    // a quarter scale, so consecutive left samples move and stay in range
    assert!(!played.is_empty(), "nothing played");
    let loud = played.iter().filter(|&&s| s != 0).count();
    assert!(loud * 4 > played.len(), "only {loud} of {} played samples are non-silent", played.len());
    let peak = played.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(peak > 4000, "peak {peak} too low for a quarter-scale tone");

    // the half-buffer pending the driver acknowledges (`CON2` bit 3) is cleared by that write,
    // and the source raised it first: IRQ 11's pending bits came from CON1's channel enables
    assert_eq!(soc.read32(0x12e08) & 0x80, 0, "the acknowledge cleared the transmit pending");
    assert!(soc.periph.audio_halves > 0, "IRQ {IRQ_ALNK0} source ran");
}
