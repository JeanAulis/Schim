//! A display-only filter over the already scrubbed log ring. Retain IDs only,
//! even while the menu is open, so a late entry cannot change a clicked index.
use super::*;

const PAGE: usize = 7;

#[derive(Default)]
pub struct RequestFilter {
    selected: Option<u64>,
    ids: Vec<u64>,
    start: usize,
}

fn request_id(entry: &LogEntry) -> Option<u64> {
    // The PAL transfer logger records "network start (id=7, kind=…)".
    // A service, component or other object's bare id is not a request.
    let network = entry.message.starts_with("network ") || entry.target.contains("::network");
    entry.message.split([' ', '(', ')', ',']).find_map(|field| {
        let id = field.strip_prefix("request_id=").or_else(|| {
            if network {
                field.strip_prefix("id=")
            } else {
                None
            }
        })?;
        id.parse().ok()
    })
}

#[derive(Clone, Copy)]
enum Item {
    Filter(Option<u64>),
    Page(usize),
}

impl RequestFilter {
    pub fn open(&mut self, logs: &[LogEntry]) {
        self.ids.clear();
        for id in logs.iter().rev().filter_map(request_id) {
            if !self.ids.contains(&id) {
                self.ids.push(id);
            }
        }
        self.start = self
            .selected
            .and_then(|id| self.ids.iter().position(|&i| i == id))
            .unwrap_or(0)
            / PAGE
            * PAGE;
    }
    fn page(&self) -> impl Iterator<Item = Item> + '_ {
        std::iter::once(Item::Filter(None))
            .chain(
                self.ids
                    .iter()
                    .skip(self.start)
                    .take(PAGE)
                    .map(|&id| Item::Filter(Some(id))),
            )
            .chain((self.start > 0).then(|| Item::Page(self.start.saturating_sub(PAGE))))
            .chain((self.start + PAGE < self.ids.len()).then_some(Item::Page(self.start + PAGE)))
    }

    /// Returns true only for a paging action so the popup can stay open.
    pub fn choose(&mut self, index: usize) -> bool {
        let item = self.page().nth(index);
        match item {
            Some(Item::Filter(id)) => self.selected = id,
            Some(Item::Page(start)) => {
                self.start = start;
                return true;
            }
            None => {}
        }
        false
    }
    pub(super) fn selected(&self) -> Option<u64> {
        self.selected
    }

    pub(super) fn options(&self) -> Vec<DropdownOption> {
        let t = i18n::t();
        self.page()
            .map(|item| {
                let (label, selected) = match item {
                    Item::Filter(id) => (label(id), id == self.selected),
                    Item::Page(start) => (
                        if start > self.start {
                            t.tr_next
                        } else {
                            t.tr_previous
                        }
                        .to_owned(),
                        false,
                    ),
                };
                DropdownOption {
                    label,
                    selected,
                    swatch: None,
                }
            })
            .collect()
    }
}

fn label(id: Option<u64>) -> String {
    id.map_or_else(
        || i18n::t().log_all_requests.to_owned(),
        |id| format!("#{id}"),
    )
}

pub(super) fn entries(
    logs: &[LogEntry],
    selected: Option<u64>,
) -> impl DoubleEndedIterator<Item = &LogEntry> + Clone {
    logs.iter()
        .filter(move |entry| selected.is_none() || request_id(entry) == selected)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_header(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    tr: Affine,
    x: f32,
    y: f32,
    w: f32,
    count: usize,
    selected: Option<u64>,
) -> f32 {
    let t = i18n::t();
    let heading = i18n::fill(t.sec_log_viewer, &[&count]);
    draw_section_heading(scene, te, pal, tr, x, y, &heading);
    let y = y + SECTION_HEADER_H;
    let style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_control);
    let specs = [
        (SettingsButtonKind::RefreshLogs, t.btn_refresh_logs),
        (
            SettingsButtonKind::CopyLogs,
            if selected.is_some() {
                t.log_copy_all
            } else {
                t.btn_copy_logs
            },
        ),
        (SettingsButtonKind::ClearLogs, t.btn_clear_logs),
    ];
    let sizes =
        specs.map(|(_, label)| (te.measure_styled_text(label, style, None).0 + 20.).max(52.));
    let mut left = x + w - sizes.iter().sum::<f32>() - 12.;
    let trigger_w = (left - x - 10.).clamp(122., 208.);
    let trigger = RectF::new(x, y, trigger_w, CONTROL_H);
    let id = DropdownId::LogRequest;
    let kind = SettingsButtonKind::DropdownTrigger(id);
    let rr = RoundedRect::from_rect(to_kurbo_rect(trigger), RADIUS_CONTROL);
    let hover = view.hovered_button == Some(kind);
    scene.fill(
        Fill::NonZero,
        tr,
        if hover {
            pal.bg_control_hover
        } else {
            pal.bg_control
        },
        None,
        &rr,
    );
    scene.stroke(
        &Stroke::new(1.),
        tr,
        if selected.is_some() || view.open_dropdown == Some(id) {
            pal.accent_mark
        } else {
            pal.border_control
        },
        None,
        &rr,
    );
    let text = label(selected);
    let text = services::fit(te, &text, style, trigger.width - 32.);
    let h = te.measure_styled_text(&text, style, None).1;
    te.draw_styled_text(
        scene,
        &text,
        PointF::new(x + 10., trigger.center().y - h / 2.),
        style,
        None,
        tr,
    );
    draw_icon(
        scene,
        Icon::ChevronDown,
        PointF::new(trigger.right() - 13., trigger.center().y),
        12.,
        pal.icon_idle,
        tr,
    );
    triggers.push((id, trigger));
    layout.body_action(kind, trigger);
    if view.values.navigation.target == Some(Destination::Preference(SettingsCategory::Logs, id)) {
        layout.target_rect = Some(trigger);
    }
    for ((kind, text), width) in specs.into_iter().zip(sizes) {
        draw_compact_button(
            scene,
            te,
            pal,
            layout,
            tr,
            RectF::new(left, y, width, CONTROL_H),
            kind,
            text,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
        left += width + 6.;
    }
    trigger.bottom() + 8.
}

#[cfg(test)]
mod tests {
    use super::*;
    fn log(msg: String) -> LogEntry {
        LogEntry {
            message: msg,
            target: "schim_app".into(),
            timestamp: "2026-12-29 12:02:11".into(),
            level: LogLevel::Debug,
        }
    }
    #[test]
    fn request_ids_match_whole_fields_and_menu_pages_are_stable() {
        let mut logs: Vec<_> = (1..=120)
            .map(|id| log(format!("network start (id={id}, kind=Models)")))
            .collect();
        logs.extend([
            log("network failed (id=7, status=407)".into()),
            log("network failed (id=70, status=429)".into()),
            log("diagnostic (request_id=7)".into()),
            log("service opened (id=7)".into()),
            log("network start (invalid_id=7, id=7x)".into()),
        ]);
        let mut filter = RequestFilter::default();
        filter.open(&logs);
        assert_eq!(filter.ids.len(), 120);
        assert_eq!(filter.ids[0], 7);
        logs.push(log("network success (id=101)".into()));
        assert!(!filter.choose(1));
        assert_eq!(filter.selected, Some(7));
        assert_eq!(entries(&logs, filter.selected).count(), 3);
        assert!(filter.choose(PAGE + 1));
        assert_eq!(filter.start, PAGE);
        assert!(filter.choose(PAGE + 1));
        assert_eq!(filter.start, 0);
        assert!(!filter.choose(0));
        assert_eq!(entries(&logs, filter.selected).count(), logs.len());
    }
}
