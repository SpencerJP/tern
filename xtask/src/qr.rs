//! A QR code drawn in the terminal, so a phone need not be typed into.

use qrcodegen::{QrCode, QrCodeEcc};

use crate::util::Result;

/// The blank border a scanner needs, in modules.
const MARGIN: i32 = 4;

/// Two rows of the code to each line of text, using the upper half block. Both colours are given,
/// so it reads the same on a dark terminal or a light one.
pub fn draw(text: &str) -> Result<String> {
    let code = QrCode::encode_text(text, QrCodeEcc::Low)
        .map_err(|e| format!("cannot make a QR code: {e}"))?;
    let edge = code.size() + MARGIN;
    let mut out = String::new();
    for top in (-MARGIN..edge).step_by(2) {
        for x in -MARGIN..edge {
            // Outside the code every module is light.
            let above = if code.get_module(x, top) { 30 } else { 97 };
            let below = if code.get_module(x, top + 1) { 40 } else { 107 };
            out.push_str(&format!("\x1b[{above};{below}m\u{2580}"));
        }
        out.push_str("\x1b[0m\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawing_has_every_module_and_a_light_border() {
        let text = "http://192.168.1.20:5173/#ws=ws://192.168.1.20:7400/?token=0123456789abcdef";
        let code = QrCode::encode_text(text, QrCodeEcc::Low).unwrap();
        let size = code.size() + 2 * MARGIN;
        let drawn = draw(text).unwrap();
        // Read the colours back into rows of modules.
        let mut rows = Vec::new();
        for line in drawn.lines() {
            let cells: Vec<(bool, bool)> = line
                .split('\u{2580}')
                .filter_map(|cell| cell.strip_prefix("\x1b[")?.strip_suffix('m'))
                // The reset at the end of a line has only one colour code.
                .filter_map(|colours| colours.split_once(';'))
                .map(|(above, below)| (above == "30", below == "40"))
                .collect();
            assert_eq!(cells.len() as i32, size);
            rows.push(cells.iter().map(|c| c.0).collect::<Vec<_>>());
            rows.push(cells.iter().map(|c| c.1).collect::<Vec<_>>());
        }
        for (y, row) in rows.iter().enumerate() {
            for (x, dark) in row.iter().enumerate() {
                let module = code.get_module(x as i32 - MARGIN, y as i32 - MARGIN);
                assert_eq!(*dark, module, "at {x},{y}");
            }
        }
        assert!(rows.len() as i32 >= size);
    }
}
