//! Telling a changed screen from a still one, by its pixels, for the
//! pictures live mode keeps (`super::sharing`).

/// The grid the pixels are sampled on, and how much a sample must move to
/// count as a change. A coarser grid misses a word typed.
pub const GRID: (usize, usize) = (256, 160);
const PIXEL_STEP: u8 = 6;

/// Tells a changed frame from the last one that counted: samples of a
/// luma grid moving by more than `PIXEL_STEP`, over more than a blinking
/// caret covers. The baseline only moves on a change, so small changes add
/// up.
#[derive(Debug)]
pub struct FrameGate {
    /// Samples a row of the grid.
    width: usize,
    base: Option<Vec<u8>>,
}

/// A change narrower than this many samples and smaller than `BIG_CHANGE`
/// is a caret blinking or a character typed, which accessibility reports.
const NARROW: usize = 3;
const BIG_CHANGE: usize = 12;

impl FrameGate {
    pub fn new(width: usize) -> Self {
        Self { width, base: None }
    }

    /// Whether `grid` differs from the baseline; the first grid counts as
    /// no change.
    pub fn changed(&mut self, grid: Vec<u8>) -> bool {
        let changed = match &self.base {
            None => {
                self.base = Some(grid);
                return false;
            }
            Some(base) if base.len() != grid.len() => true,
            Some(base) => {
                let moved = base
                    .iter()
                    .zip(&grid)
                    .enumerate()
                    .filter(|(_, (a, b))| a.abs_diff(**b) > PIXEL_STEP)
                    .map(|(at, _)| at % self.width.max(1));
                let (mut count, mut left, mut right) = (0, usize::MAX, 0);

                for column in moved {
                    count += 1;
                    left = left.min(column);
                    right = right.max(column);
                }

                count >= BIG_CHANGE || (count > 0 && right - left + 1 >= NARROW)
            }
        };

        if changed {
            self.base = Some(grid);
        }

        changed
    }
}

/// A BGRA image, `width` by `height` with `row` bytes a row, as a luma grid
/// of `grid` samples: each the mean luma of the pixels in its cell.
pub fn sample(
    bgra: &[u8],
    width: usize,
    height: usize,
    row: usize,
    grid: (usize, usize),
) -> Vec<u8> {
    let (columns, rows) = grid;
    let mut sums = vec![(0u32, 0u32); columns * rows];

    if width == 0 || height == 0 || columns == 0 || rows == 0 {
        return vec![0; columns * rows];
    }

    for y in 0..height {
        let cell_row = y * rows / height;

        for x in 0..width {
            let at = y * row + x * 4;
            let luma = match bgra.get(at..at + 4) {
                Some(&[b, g, r, _]) => {
                    (u32::from(b) * 29 + u32::from(g) * 150 + u32::from(r) * 77) >> 8
                }
                _ => 0,
            };
            let cell = &mut sums[cell_row * columns + x * columns / width];
            cell.0 += luma;
            cell.1 += 1;
        }
    }

    sums.into_iter()
        .map(|(sum, count)| u8::try_from(sum / count.max(1)).unwrap_or(u8::MAX))
        .collect()
}
