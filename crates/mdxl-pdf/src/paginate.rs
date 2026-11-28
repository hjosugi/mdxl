//! Cutting a sheet's print area into pages the way Excel does.
//!
//! Rows and columns are never split. A page takes as many as fit in the
//! printable area at the chosen scale; a manual break ends the page early;
//! print titles are repeated in front of every page that starts after them.
//! Pages run "down, then over": all row bands of the first column band, then
//! the next column band.

/// One visible row or column: its sheet index and its size in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Track {
    pub index: i32,
    pub size: f64,
}

/// The rows (or columns) one page shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Band {
    /// Print titles repeated in front of the body.
    pub titles: Vec<Track>,
    pub body: Vec<Track>,
}

#[cfg(test)]
impl Band {
    pub fn size(&self) -> f64 {
        self.titles.iter().chain(&self.body).map(|t| t.size).sum()
    }
}

/// Slack for sums of many floating point sizes.
const EPS: f64 = 1e-6;

/// Splits one axis into bands.
///
/// * `tracks`: the visible rows/columns of the print area, in order.
/// * `titles`: the visible rows/columns of the print-title range.
/// * `breaks`: a manual break follows each listed index.
/// * `first`: space on the first page; `rest`: on every later page (pixels at
///   the sheet's own scale, i.e. already divided by the zoom factor).
pub(crate) fn split_axis(
    tracks: &[Track],
    titles: &[Track],
    breaks: &[i32],
    first: f64,
    rest: f64,
) -> Vec<Band> {
    let mut bands = Vec::new();
    let mut i = 0;
    while i < tracks.len() {
        let space = if bands.is_empty() { first } else { rest };
        let start = tracks[i].index;
        let mut shown: Vec<Track> = titles.iter().copied().filter(|t| t.index < start).collect();
        let mut used: f64 = shown.iter().map(|t| t.size).sum();
        // Titles that would leave no room for anything else are dropped
        // rather than printed alone on every page.
        if used + tracks[i].size > space + EPS && used > 0.0 {
            shown.clear();
            used = 0.0;
        }
        let mut j = i;
        while j < tracks.len() {
            if j > i && used + tracks[j].size > space + EPS {
                break;
            }
            used += tracks[j].size;
            j += 1;
            if j < tracks.len() && break_between(breaks, tracks[j - 1].index, tracks[j].index) {
                break;
            }
        }
        bands.push(Band {
            titles: shown,
            body: tracks[i..j].to_vec(),
        });
        i = j;
    }
    bands
}

/// True when a manual break falls between two consecutive visible tracks
/// (the break may sit on a hidden one in between).
fn break_between(breaks: &[i32], before: i32, after: i32) -> bool {
    breaks.iter().any(|b| *b >= before && *b < after)
}

/// What the scale setting asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Zoom {
    /// A fixed factor (1.0 = 100 %).
    Factor(f64),
    Preview,
    /// At most this many pages across and down; 0 leaves a direction free.
    Fit {
        wide: u32,
        tall: u32,
    },
}

pub(crate) struct AxisInput<'a> {
    pub tracks: &'a [Track],
    pub titles: &'a [Track],
    pub breaks: &'a [i32],
    /// Printable length in pixels at 100 %, on the first page and on later ones.
    pub first: f64,
    pub rest: f64,
    /// Pixels at the sheet's own scale taken on every page by something that
    /// zooms with the sheet (the row/column headings).
    pub reserve: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pagination {
    /// Zoom factor in effect.
    pub scale: f64,
    pub cols: Vec<Band>,
    pub rows: Vec<Band>,
}

impl Pagination {
    /// Pages in print order: `(column band, row band)`.
    pub fn pages(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::with_capacity(self.cols.len() * self.rows.len());
        for c in 0..self.cols.len() {
            for r in 0..self.rows.len() {
                out.push((c, r));
            }
        }
        out
    }
}

fn split_at(axis: &AxisInput, scale: f64, manual: bool) -> Vec<Band> {
    split_axis(
        axis.tracks,
        axis.titles,
        if manual { axis.breaks } else { &[] },
        axis.first / scale - axis.reserve,
        axis.rest / scale - axis.reserve,
    )
}

/// Paginates a sheet.
///
/// "Fit to pages" picks the largest whole percentage, never above 100, at
/// which the sheet needs no more pages than asked; like Excel it ignores
/// manual breaks while doing so.
pub(crate) fn paginate(cols: &AxisInput, rows: &AxisInput, zoom: Zoom) -> Pagination {
    match zoom {
        Zoom::Preview => {
            // A saved print area in page-break preview is often laid out right
            // up to the printer edges. Allow up to 10% for device/font metrics,
            // while preserving the author's breaks and any genuine overflow.
            let band_count = |axis: &AxisInput| {
                axis.tracks
                    .windows(2)
                    .filter(|p| break_between(axis.breaks, p[0].index, p[1].index))
                    .count()
                    + 1
            };
            let (width, height) = (band_count(cols), band_count(rows));
            for percent in (90..=100).rev() {
                let scale = f64::from(percent) / 100.;
                let (c, r) = (split_at(cols, scale, true), split_at(rows, scale, true));
                if c.len() <= width && r.len() <= height {
                    return Pagination {
                        scale,
                        cols: c,
                        rows: r,
                    };
                }
            }
            paginate(cols, rows, Zoom::Factor(1.0))
        }
        Zoom::Factor(f) => {
            let scale = if f.is_finite() {
                f.clamp(0.1, 4.0)
            } else {
                1.0
            };
            Pagination {
                scale,
                cols: split_at(cols, scale, true),
                rows: split_at(rows, scale, true),
            }
        }
        Zoom::Fit { wide, tall } => {
            let fits = |percent: u32| {
                let scale = percent as f64 / 100.0;
                let c = split_at(cols, scale, false);
                let r = split_at(rows, scale, false);
                let ok = (wide == 0 || c.len() <= wide as usize)
                    && (tall == 0 || r.len() <= tall as usize);
                (ok, scale, c, r)
            };
            // The page count only grows with the scale, so bisect.
            let (mut lo, mut hi) = (10u32, 100u32);
            let top = fits(hi);
            if top.0 {
                return Pagination {
                    scale: top.1,
                    cols: top.2,
                    rows: top.3,
                };
            }
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                if fits(mid).0 {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            let (_, scale, c, r) = fits(lo);
            Pagination {
                scale,
                cols: c,
                rows: r,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: i32, size: f64) -> Vec<Track> {
        (1..=n).map(|index| Track { index, size }).collect()
    }

    fn indices(b: &Band) -> (Vec<i32>, Vec<i32>) {
        (
            b.titles.iter().map(|t| t.index).collect(),
            b.body.iter().map(|t| t.index).collect(),
        )
    }

    #[test]
    fn rows_fill_pages_without_splitting() {
        let rows = tracks(10, 20.0);
        let bands = split_axis(&rows, &[], &[], 70.0, 70.0);
        let sizes: Vec<usize> = bands.iter().map(|b| b.body.len()).collect();
        assert_eq!(sizes, vec![3, 3, 3, 1]);
        assert_eq!(bands[1].body[0].index, 4);
        // An exact fit stays on the page.
        assert_eq!(split_axis(&rows, &[], &[], 200.0, 200.0).len(), 1);
    }

    #[test]
    fn a_shorter_first_page_is_honoured() {
        let rows = tracks(10, 20.0);
        let bands = split_axis(&rows, &[], &[], 45.0, 100.0);
        let sizes: Vec<usize> = bands.iter().map(|b| b.body.len()).collect();
        assert_eq!(sizes, vec![2, 5, 3]);
    }

    #[test]
    fn manual_breaks_end_the_page() {
        let rows = tracks(10, 20.0);
        let bands = split_axis(&rows, &[], &[2, 5], 1000.0, 1000.0);
        let sizes: Vec<usize> = bands.iter().map(|b| b.body.len()).collect();
        assert_eq!(sizes, vec![2, 3, 5]);
        // A break on a hidden row still separates its visible neighbours.
        let visible: Vec<Track> = rows.iter().copied().filter(|t| t.index != 5).collect();
        let bands = split_axis(&visible, &[], &[5], 1000.0, 1000.0);
        assert_eq!(indices(&bands[0]).1, vec![1, 2, 3, 4]);
        assert_eq!(indices(&bands[1]).1, vec![6, 7, 8, 9, 10]);
        // A break after the last row adds no empty page.
        assert_eq!(split_axis(&rows, &[], &[10], 1000.0, 1000.0).len(), 1);
    }

    #[test]
    fn titles_repeat_on_later_pages_and_take_room() {
        let rows = tracks(10, 20.0);
        let titles = &rows[..2];
        let bands = split_axis(&rows, titles, &[], 100.0, 100.0);
        assert_eq!(indices(&bands[0]), (vec![], vec![1, 2, 3, 4, 5]));
        assert_eq!(indices(&bands[1]), (vec![1, 2], vec![6, 7, 8]));
        assert_eq!(indices(&bands[2]), (vec![1, 2], vec![9, 10]));
        assert!(bands.iter().all(|b| b.size() <= 100.0));
        // A print area that starts below the titles shows them on page one too.
        let bands = split_axis(&rows[4..], titles, &[], 100.0, 100.0);
        assert_eq!(indices(&bands[0]), (vec![1, 2], vec![5, 6, 7]));
    }

    #[test]
    fn oversized_tracks_and_titles_still_make_progress() {
        let rows = vec![
            Track {
                index: 1,
                size: 500.0,
            },
            Track {
                index: 2,
                size: 20.0,
            },
        ];
        let bands = split_axis(&rows, &[], &[], 100.0, 100.0);
        assert_eq!(bands.len(), 2);
        // Titles as tall as the page are dropped instead of looping forever.
        let many = tracks(6, 60.0);
        let bands = split_axis(&many, &many[..2], &[], 100.0, 100.0);
        assert_eq!(bands.len(), 6);
        assert!(bands.iter().all(|b| b.titles.is_empty()));
        assert!(split_axis(&[], &[], &[], 100.0, 100.0).is_empty());
    }

    fn axis<'a>(tracks: &'a [Track], breaks: &'a [i32], space: f64) -> AxisInput<'a> {
        AxisInput {
            tracks,
            titles: &[],
            breaks,
            first: space,
            rest: space,
            reserve: 0.0,
        }
    }

    #[test]
    fn percent_scale_changes_capacity() {
        let cols = tracks(10, 100.0);
        let rows = tracks(40, 20.0);
        let p = paginate(
            &axis(&cols, &[], 500.0),
            &axis(&rows, &[], 400.0),
            Zoom::Factor(1.0),
        );
        assert_eq!((p.cols.len(), p.rows.len()), (2, 2));
        let p = paginate(
            &axis(&cols, &[], 500.0),
            &axis(&rows, &[], 400.0),
            Zoom::Factor(0.5),
        );
        assert_eq!((p.cols.len(), p.rows.len()), (1, 1));
        assert_eq!(p.scale, 0.5);
    }

    #[test]
    fn pages_run_down_then_over() {
        let cols = tracks(4, 100.0);
        let rows = tracks(4, 100.0);
        let p = paginate(
            &axis(&cols, &[], 200.0),
            &axis(&rows, &[], 200.0),
            Zoom::Factor(1.0),
        );
        assert_eq!(p.pages(), vec![(0, 0), (0, 1), (1, 0), (1, 1)]);
    }

    #[test]
    fn preview_preserves_near_fitting_manual_bands() {
        let cols = tracks(4, 50.0);
        let rows = tracks(10, 10.0);
        let axes = (axis(&cols, &[2], 95.0), axis(&rows, &[], 92.0));
        let saved = paginate(&axes.0, &axes.1, Zoom::Preview);
        assert_eq!(saved.scale, 0.92);
        assert_eq!(saved.pages(), vec![(0, 0), (1, 0)]);
        let narrow = axis(&cols, &[2], 75.0);
        assert_eq!(
            paginate(&narrow, &axes.1, Zoom::Preview),
            paginate(&narrow, &axes.1, Zoom::Factor(1.0))
        );
    }

    #[test]
    fn fit_picks_the_largest_whole_percentage() {
        let cols = tracks(10, 100.0); // 1000 px wide
        let rows = tracks(100, 20.0); // 2000 px tall
        // One page wide: 640 / 1000 -> 64 %.
        let p = paginate(
            &axis(&cols, &[], 640.0),
            &axis(&rows, &[], 900.0),
            Zoom::Fit { wide: 1, tall: 0 },
        );
        assert_eq!(p.scale, 0.64);
        assert_eq!(p.cols.len(), 1);
        assert_eq!(p.rows.len(), 2);
        // One page each way: the height binds (900 / 2000 -> 45 %).
        let p = paginate(
            &axis(&cols, &[], 640.0),
            &axis(&rows, &[], 900.0),
            Zoom::Fit { wide: 1, tall: 1 },
        );
        assert_eq!(p.scale, 0.45);
        assert_eq!((p.cols.len(), p.rows.len()), (1, 1));
        // Never enlarges.
        let p = paginate(
            &axis(&cols[..2], &[], 640.0),
            &axis(&rows[..5], &[], 900.0),
            Zoom::Fit { wide: 1, tall: 1 },
        );
        assert_eq!(p.scale, 1.0);
        // Manual breaks are ignored while fitting.
        let p = paginate(
            &axis(&cols[..2], &[1], 640.0),
            &axis(&rows[..5], &[2], 900.0),
            Zoom::Fit { wide: 1, tall: 1 },
        );
        assert_eq!((p.cols.len(), p.rows.len()), (1, 1));
        // Two pages down.
        let p = paginate(
            &axis(&cols, &[], 2000.0),
            &axis(&rows, &[], 900.0),
            Zoom::Fit { wide: 0, tall: 2 },
        );
        assert_eq!(p.scale, 0.9);
        assert_eq!(p.rows.len(), 2);
    }
}
