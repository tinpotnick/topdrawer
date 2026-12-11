//! Development helper: write a QR code for some text as a PGM picture, for
//! testing the scanner.
//!
//!     cargo run -p topdrawer-shell --example qr -- "otpauth://totp/…" out.pgm

use qrcode::{Color, QrCode};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(text), Some(path)) = (args.next(), args.next()) else {
        eprintln!("usage: qr <text> <out.pgm>");
        std::process::exit(2);
    };
    let code = QrCode::new(text.as_bytes()).expect("too long for a QR code");
    let (n, scale, quiet) = (code.width(), 8, 32);
    let side = n * scale + 2 * quiet;
    let mut out = format!("P5\n{side} {side}\n255\n").into_bytes();
    let mut luma = vec![255u8; side * side];
    for (i, c) in code.to_colors().iter().enumerate() {
        if *c == Color::Dark {
            for dy in 0..scale {
                for dx in 0..scale {
                    luma[(quiet + (i / n) * scale + dy) * side + quiet + (i % n) * scale + dx] = 0;
                }
            }
        }
    }
    out.extend_from_slice(&luma);
    std::fs::write(path, out).expect("could not write the picture");
}
