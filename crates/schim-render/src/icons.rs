//! Monochrome line icons for the floating toolbars, authored on a 24×24 grid.
//!
//! Icons are vector paths drawn straight into the `vello::Scene`, so they stay
//! sharp at any scale factor and never depend on system fonts. Secondary parts
//! are painted at reduced opacity, matching the "ghost" edges of the menu bar mark.

use vello::Scene;
use vello::kurbo::{Affine, BezPath, Cap, Join, Stroke};
use vello::peniko::{Color, Fill};

use schim_core::PointF;

/// Side length of the design grid every path below is authored on.
const GRID: f64 = 24.0;
/// Stroke width in grid units (about 1.4 pt when drawn at 18 pt).
const STROKE: f64 = 1.9;
/// Opacity of secondary "ghost" parts relative to the icon color.
const GHOST: f32 = 0.42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    Select,
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Highlighter,
    Step,
    Mosaic,
    Blur,
    Freehand,
    Marquee,
    Text,
    Undo,
    Redo,
    Pin,
    Ocr,
    Scan,
    Watermark,
    Translate,
    Globe,
    Video,
    Gif,
    ScrollCapture,
    Save,
    SaveAs,
    Clipboard,
    Check,
    Close,
    Passthrough,
    Sliders,
    Keyboard,
    LogDoc,
    Message,
    Search,
    More,
    Update,
    Brand,
    ChevronDown,
    ModCmd,
    ModShift,
    ModAlt,
    ModCtrl,
    Minus,
    Plus,
}

/// One painted layer of an icon: SVG path data plus how to paint it.
#[derive(Debug, Clone, Copy)]
struct Layer {
    path: &'static str,
    filled: bool,
    ghost: bool,
}

const fn line(path: &'static str) -> Layer {
    Layer {
        path,
        filled: false,
        ghost: false,
    }
}

const fn solid(path: &'static str) -> Layer {
    Layer {
        path,
        filled: true,
        ghost: false,
    }
}

const fn ghost_line(path: &'static str) -> Layer {
    Layer {
        path,
        filled: false,
        ghost: true,
    }
}

const fn ghost_solid(path: &'static str) -> Layer {
    Layer {
        path,
        filled: true,
        ghost: true,
    }
}

impl Icon {
    fn layers(self) -> &'static [Layer] {
        match self {
            Self::Select => const { &[line("M5.5 4 L19.5 10 L13.2 12.6 L10.6 19 Z")] },
            Self::Rect => {
                const {
                    &[line(
                        "M6 5.5 H18 A2 2 0 0 1 20 7.5 V16.5 A2 2 0 0 1 18 18.5 H6 \
                     A2 2 0 0 1 4 16.5 V7.5 A2 2 0 0 1 6 5.5 Z",
                    )]
                }
            }
            Self::Ellipse => {
                const {
                    &[line(
                        "M20.2 12 A8.2 8.2 0 1 1 3.8 12 A8.2 8.2 0 1 1 20.2 12 Z",
                    )]
                }
            }
            Self::Arrow => const { &[line("M5 19 L18.4 5.6 M9.5 5 H19 V14.5")] },
            Self::Pen => {
                const {
                    &[
                        line(
                            "M4.5 19.5 L5.7 15 L15.8 4.9 A1.9 1.9 0 0 1 18.5 4.9 L19.1 5.5 \
                         A1.9 1.9 0 0 1 19.1 8.2 L9 18.3 Z",
                        ),
                        line("M13.8 6.9 L17.1 10.2"),
                    ]
                }
            }
            Self::Highlighter => {
                const {
                    &[
                        // Upright marker: barrel, shoulder, slanted chisel nib, painted stroke.
                        line(
                            "M8.2 10.6 V4.6 A1.4 1.4 0 0 1 9.6 3.2 H14.4 A1.4 1.4 0 0 1 15.8 4.6 V10.6 Z",
                        ),
                        line("M8.2 10.6 L9.9 14 H14.1 L15.8 10.6"),
                        solid("M10 14.4 H14 V16 L10 17.8 Z"),
                        ghost_solid("M4 19.4 H20 V22.2 H4 Z"),
                    ]
                }
            }
            Self::Step => {
                const {
                    &[
                        line("M20.5 12 A8.5 8.5 0 1 1 3.5 12 A8.5 8.5 0 1 1 20.5 12 Z"),
                        line("M10 9.8 L12.4 8 V16"),
                    ]
                }
            }
            Self::Mosaic => {
                const {
                    &[
                        solid(
                            "M4.5 4.5 H9.5 V9.5 H4.5 Z M14.5 4.5 H19.5 V9.5 H14.5 Z \
                         M9.5 9.5 H14.5 V14.5 H9.5 Z M4.5 14.5 H9.5 V19.5 H4.5 Z \
                         M14.5 14.5 H19.5 V19.5 H14.5 Z",
                        ),
                        ghost_solid(
                            "M9.5 4.5 H14.5 V9.5 H9.5 Z M4.5 9.5 H9.5 V14.5 H4.5 Z \
                         M14.5 9.5 H19.5 V14.5 H14.5 Z M9.5 14.5 H14.5 V19.5 H9.5 Z",
                        ),
                    ]
                }
            }
            Self::Blur => {
                const {
                    &[
                        ghost_solid("M12 3.5 C9 6.8 5.8 10.8 5.8 14.4 A6.2 6.2 0 0 0 12 20.6 Z"),
                        line(
                            "M12 3.5 C9 6.8 5.8 10.8 5.8 14.4 A6.2 6.2 0 0 0 18.2 14.4 \
                         C18.2 10.8 15 6.8 12 3.5 Z",
                        ),
                    ]
                }
            }
            Self::Freehand => {
                const {
                    &[line(
                        "M4.5 16.5 C7.5 7.5 10.5 7.5 12 12.5 C13.5 17.5 16.5 17.5 19.5 7.5",
                    )]
                }
            }
            Self::Marquee => {
                const {
                    &[
                        line(
                            "M4.5 9 V5.5 H8 M16 5.5 H19.5 V9 \
                         M19.5 15 V18.5 H16 M8 18.5 H4.5 V15",
                        ),
                        ghost_line(
                            "M10.5 5.5 H13.5 M10.5 18.5 H13.5 M4.5 11.5 V12.5 M19.5 11.5 V12.5",
                        ),
                    ]
                }
            }
            Self::Text => const { &[line("M5 7.5 V5 H19 V7.5 M12 5 V19 M9 19 H15")] },
            Self::Undo => {
                const {
                    &[line(
                        "M8.5 4.5 L4 9 L8.5 13.5 M4 9 H14.8 A5.1 5.1 0 0 1 14.8 19.2 H10.5",
                    )]
                }
            }
            Self::Redo => {
                const {
                    &[line(
                        "M15.5 4.5 L20 9 L15.5 13.5 M20 9 H9.2 A5.1 5.1 0 0 0 9.2 19.2 H13.5",
                    )]
                }
            }
            Self::Pin => {
                const {
                    &[line(
                        "M8.5 4 H15.5 M9.8 4 V9.6 L6.8 14.2 H17.2 L14.2 9.6 V4 M12 14.2 V20.8",
                    )]
                }
            }
            Self::Globe => {
                const {
                    &[
                        line("M21 12 A9 9 0 1 1 3 12 A9 9 0 1 1 21 12 Z M3 12 H21"),
                        ghost_line("M12 3 C6 8 6 16 12 21 C18 16 18 8 12 3 Z"),
                    ]
                }
            }
            Self::Scan => {
                const {
                    &[
                        line(
                            "M3 8V3H8 M16 3H21V8 M21 16V21H16 M8 21H3V16 M7 7V17 M10 7V17 M14 7V17 M17 7V17",
                        ),
                        ghost_line("M3 12H21"),
                    ]
                }
            }
            Self::Watermark => {
                const {
                    &[
                        line(
                            "M5 17V15Q5 13 8 13H9V11L8 7A4 4 0 1 1 16 7L15 11V13H16Q19 13 19 15V17Z",
                        ),
                        ghost_line("M4 21H20"),
                    ]
                }
            }
            Self::Translate => {
                const {
                    &[line(
                        "M3 6 H15 M9 3 V6 M12 6 Q11 12 4 16 M6 9 L11 14 M12 21 L17 9 L22 21 M14 17 H20",
                    )]
                }
            }
            Self::Ocr => {
                const {
                    &[
                        line(
                            "M3.8 8.4 V5.8 A2 2 0 0 1 5.8 3.8 H8.4 M15.6 3.8 H18.2 \
                         A2 2 0 0 1 20.2 5.8 V8.4 M20.2 15.6 V18.2 A2 2 0 0 1 18.2 20.2 H15.6 \
                         M8.4 20.2 H5.8 A2 2 0 0 1 3.8 18.2 V15.6",
                        ),
                        line("M8 8.8 H16 M8 12 H16 M8 15.2 H12.6"),
                    ]
                }
            }
            Self::Video => {
                const {
                    &[line(
                        "M5 6.8 H13 A2 2 0 0 1 15 8.8 V15.2 A2 2 0 0 1 13 17.2 H5 \
                     A2 2 0 0 1 3 15.2 V8.8 A2 2 0 0 1 5 6.8 Z M15 10.4 L21 7.4 V16.6 L15 13.6",
                    )]
                }
            }
            Self::Gif => {
                const {
                    &[
                        line("M3.8 11 V10 A4 4 0 0 1 7.8 6 H19.6 M16.6 3 L19.8 6 L16.6 9"),
                        line("M20.2 13 V14 A4 4 0 0 1 16.2 18 H4.4 M7.4 15 L4.2 18 L7.4 21"),
                        solid("M10.4 9.4 L14.8 12 L10.4 14.6 Z"),
                    ]
                }
            }
            Self::ScrollCapture => {
                const {
                    &[
                        ghost_line(
                            "M6 4 H18 A2 2 0 0 1 20 6 V14 A2 2 0 0 1 18 16 H6 \
                             A2 2 0 0 1 4 14 V6 A2 2 0 0 1 6 4 Z",
                        ),
                        line("M12 8 V19.5 M8.5 16 L12 19.5 L15.5 16"),
                    ]
                }
            }
            Self::Save => {
                const {
                    &[line(
                        "M12 3.8 V14.6 M7.4 10.2 L12 14.8 L16.6 10.2 \
                     M4.2 15.4 V17.8 A2.2 2.2 0 0 0 6.4 20 H17.6 A2.2 2.2 0 0 0 19.8 17.8 V15.4",
                    )]
                }
            }
            Self::SaveAs => {
                const {
                    &[
                        ghost_line(
                            "M3.8 7.2 A1.8 1.8 0 0 1 5.6 5.4 H9.8 L11.8 7.6 H18.4 \
                             A1.8 1.8 0 0 1 20.2 9.4 V17.6 A1.8 1.8 0 0 1 18.4 19.4 H5.6 \
                             A1.8 1.8 0 0 1 3.8 17.6 Z",
                        ),
                        line("M12 10.4 V16.4 M9.4 13.8 L12 16.4 L14.6 13.8"),
                    ]
                }
            }
            Self::Clipboard => {
                const {
                    &[
                        line(
                            "M8.8 5.2 H7.2 A2 2 0 0 0 5.2 7.2 V18.6 A2 2 0 0 0 7.2 20.6 H16.8 \
                         A2 2 0 0 0 18.8 18.6 V7.2 A2 2 0 0 0 16.8 5.2 H15.2",
                        ),
                        line(
                            "M9.8 3.4 H14.2 A1 1 0 0 1 15.2 4.4 V6 A1 1 0 0 1 14.2 7 H9.8 \
                         A1 1 0 0 1 8.8 6 V4.4 A1 1 0 0 1 9.8 3.4 Z",
                        ),
                        ghost_line("M9 12 H15 M9 15.8 H13"),
                    ]
                }
            }
            Self::Check => const { &[line("M4.8 12.6 L9.8 17.6 L19.4 6.8")] },
            Self::Close => const { &[line("M6.5 6.5 L17.5 17.5 M17.5 6.5 L6.5 17.5")] },
            Self::Passthrough => {
                const {
                    &[
                        ghost_line(
                            "M8 17 H6 A2 2 0 0 1 4 15 V6 A2 2 0 0 1 6 4 H16 A2 2 0 0 1 18 6 V8",
                        ),
                        line("M10.6 10.6 L20.4 14.4 L16.2 16.1 L14.5 20.4 Z"),
                    ]
                }
            }
            Self::Sliders => {
                const {
                    &[
                        line("M4 7 H11 M15 7 H20 M4 12 H7 M11 12 H20 M4 17 H14 M18 17 H20"),
                        line("M13 5 A2 2 0 1 0 13 9 A2 2 0 1 0 13 5 Z"),
                        line("M9 10 A2 2 0 1 0 9 14 A2 2 0 1 0 9 10 Z"),
                        line("M16 15 A2 2 0 1 0 16 19 A2 2 0 1 0 16 15 Z"),
                    ]
                }
            }
            Self::Keyboard => {
                const {
                    &[
                        line(
                            "M4.5 6.5 H19.5 A2 2 0 0 1 21.5 8.5 V15.5 A2 2 0 0 1 19.5 17.5 H4.5 \
                             A2 2 0 0 1 2.5 15.5 V8.5 A2 2 0 0 1 4.5 6.5 Z",
                        ),
                        ghost_line("M6 10.5 H8 M10.5 10.5 H13.5 M16 10.5 H18 M7.5 14 H16.5"),
                    ]
                }
            }
            Self::More => {
                const {
                    &[solid(
                        "M3 12a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M10 12a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M17 12a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
                    )]
                }
            }
            Self::Search => {
                const {
                    &[line(
                        "M16.5 16.5L21 21 M18 10.5a7.5 7.5 0 1 1-15 0a7.5 7.5 0 1 1 15 0",
                    )]
                }
            }
            Self::Update => {
                const {
                    &[line(
                        "M20 8A9 9 0 1 0 21 14 M20 3V8H15 M12 17V7 M8.5 10.5 12 7 15.5 10.5",
                    )]
                }
            }
            Self::Brand => {
                const {
                    &[
                        line("M11 3H5Q3 3 3 5V11 M13 16H20 M16.5 12.5V19.5"),
                        ghost_line("M15 3H17Q19 3 19 5V9 M3 15V17Q3 19 5 19H9"),
                    ]
                }
            }
            Self::Message => {
                const {
                    &[
                        line(
                            "M6 4 H18 Q21 4 21 7 V14 Q21 17 18 17 H10 L4 21 V17 Q3 16 3 14 V7 Q3 4 6 4 Z",
                        ),
                        ghost_line("M7 9 H17 M7 12 H14"),
                    ]
                }
            }
            Self::LogDoc => {
                const {
                    &[
                        line(
                            "M6 3.5 H14.5 L18.5 7.5 V18.5 A2 2 0 0 1 16.5 20.5 H6 \
                             A2 2 0 0 1 4 18.5 V5.5 A2 2 0 0 1 6 3.5 Z",
                        ),
                        ghost_line("M8 11 H15 M8 14.2 H15 M8 17.4 H12"),
                    ]
                }
            }
            Self::ChevronDown => const { &[line("M6.5 9.5 L12 15 L17.5 9.5")] },
            Self::ModCmd => {
                const {
                    &[line(
                        "M9.5 16.85 A2.35 2.35 0 1 1 7.15 14.5 H16.85 \
                         A2.35 2.35 0 1 1 14.5 16.85 V7.15 A2.35 2.35 0 1 1 16.85 9.5 \
                         H7.15 A2.35 2.35 0 1 1 9.5 7.15 Z",
                    )]
                }
            }
            Self::ModShift => const { &[line("M12 4.0 L19.4 11.8 H14.8 V19.4 H9.2 V11.8 H4.6 Z")] },
            Self::ModAlt => const { &[line("M4.8 6.8 H9.4 L14.6 17.2 H19.2 M14.2 6.8 H19.2")] },
            Self::ModCtrl => const { &[line("M5.8 14.8 L12 8.2 L18.2 14.8")] },
            Self::Minus => const { &[line("M5.5 12 H18.5")] },
            Self::Plus => const { &[line("M12 5.5 V18.5 M5.5 12 H18.5")] },
        }
    }
}

/// Draws `icon` as a `size` × `size` square centered on `center` (in `transform` space).
pub(crate) fn draw_icon(
    scene: &mut Scene,
    icon: Icon,
    center: PointF,
    size: f32,
    color: Color,
    transform: Affine,
) {
    let half = f64::from(size) * 0.5;
    let place = transform
        * Affine::translate((f64::from(center.x) - half, f64::from(center.y) - half))
        * Affine::scale(f64::from(size) / GRID);
    let stroke = Stroke::new(STROKE)
        .with_caps(Cap::Round)
        .with_join(Join::Round);

    for layer in icon.layers() {
        // Path data is static and covered by `every_icon_path_parses_inside_the_grid`.
        let Ok(path) = BezPath::from_svg(layer.path) else {
            continue;
        };
        let paint = if layer.ghost {
            color.multiply_alpha(GHOST)
        } else {
            color
        };
        if layer.filled {
            scene.fill(Fill::NonZero, place, paint, None, &path);
        } else {
            scene.stroke(&stroke, place, paint, None, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vello::kurbo::Shape;

    const ALL: [Icon; 44] = [
        Icon::Select,
        Icon::Rect,
        Icon::Ellipse,
        Icon::Arrow,
        Icon::Pen,
        Icon::Highlighter,
        Icon::Step,
        Icon::Mosaic,
        Icon::Blur,
        Icon::Freehand,
        Icon::Marquee,
        Icon::Text,
        Icon::Undo,
        Icon::Redo,
        Icon::Pin,
        Icon::Ocr,
        Icon::Scan,
        Icon::Watermark,
        Icon::Translate,
        Icon::Globe,
        Icon::Video,
        Icon::Gif,
        Icon::ScrollCapture,
        Icon::Save,
        Icon::SaveAs,
        Icon::Clipboard,
        Icon::Check,
        Icon::Close,
        Icon::Passthrough,
        Icon::Sliders,
        Icon::Keyboard,
        Icon::LogDoc,
        Icon::Search,
        Icon::More,
        Icon::Update,
        Icon::Brand,
        Icon::Message,
        Icon::ChevronDown,
        Icon::ModCmd,
        Icon::ModShift,
        Icon::ModAlt,
        Icon::ModCtrl,
        Icon::Minus,
        Icon::Plus,
    ];

    #[test]
    fn every_icon_path_parses_inside_the_grid() {
        for icon in ALL {
            assert!(!icon.layers().is_empty(), "{icon:?} has no layers");
            for layer in icon.layers() {
                let path = BezPath::from_svg(layer.path)
                    .unwrap_or_else(|e| panic!("{icon:?}: bad path {:?}: {e:?}", layer.path));
                let b = path.bounding_box();
                assert!(
                    b.x0 >= 1.0 && b.y0 >= 1.0 && b.x1 <= GRID - 1.0 && b.y1 <= GRID - 1.0,
                    "{icon:?} leaves the grid: {b:?}"
                );
            }
        }
    }
}
