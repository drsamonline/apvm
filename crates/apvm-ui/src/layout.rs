//! Android layout XML inflator and pure-Rust measure/layout engine.

use apvm_apk::{AttrValue, ResourceTable, XmlElement};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    Container { horizontal: bool },
    Toolbar,
    TextView,
    EditText,
    Button,
    CheckBox,
    ProgressBar,
    ImageView,
    ListView,
    WebView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeSpec {
    MatchParent,
    WrapContent,
    FixedPx(i32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone)]
pub struct ViewNode {
    pub control_id: u16,
    pub raw_tag: String,
    pub res_id: Option<u32>,
    pub id_name: Option<String>,
    pub kind: ViewKind,
    pub text: String,
    pub hint: String,
    pub checked: bool,
    pub visible: bool,
    pub width_spec: SizeSpec,
    pub height_spec: SizeSpec,
    pub padding: i32,
    pub margin: i32,
    pub rect: Rect,
    pub children: Vec<ViewNode>,
}

fn classify_tag(tag: &str, elem: &XmlElement) -> ViewKind {
    let short = tag.rsplit('.').next().unwrap_or(tag);
    match short {
        "Toolbar" | "ActionBar" | "MaterialToolbar" => ViewKind::Toolbar,
        "TextView" | "AppCompatTextView" | "MaterialTextView" | "CheckedTextView" => {
            ViewKind::TextView
        }
        "EditText" | "AppCompatEditText" | "TextInputEditText" | "AutoCompleteTextView" => {
            ViewKind::EditText
        }
        "Button"
        | "AppCompatButton"
        | "MaterialButton"
        | "FloatingActionButton"
        | "ImageButton" => ViewKind::Button,
        "CheckBox" | "AppCompatCheckBox" | "Switch" | "SwitchCompat" | "SwitchMaterial"
        | "RadioButton" | "ToggleButton" => ViewKind::CheckBox,
        "ProgressBar" | "SeekBar" => ViewKind::ProgressBar,
        "ImageView" | "AppCompatImageView" => ViewKind::ImageView,
        "ListView" | "RecyclerView" | "GridView" => ViewKind::ListView,
        "WebView" => ViewKind::WebView,
        _ => {
            // Orientation: 0 = horizontal, 1 = vertical (Android default for LinearLayout)
            let horizontal = elem.attr_u32("orientation") == Some(0);
            ViewKind::Container { horizontal }
        }
    }
}

fn parse_size_spec(elem: &XmlElement, attr: &str) -> SizeSpec {
    match elem.attr(attr).map(|a| &a.value) {
        Some(AttrValue::Int(-1)) => SizeSpec::MatchParent,
        Some(AttrValue::Int(-2)) => SizeSpec::WrapContent,
        Some(AttrValue::Int(v)) if *v >= 0 => SizeSpec::FixedPx(*v),
        Some(AttrValue::Raw(0x05, packed)) => {
            // Android complex dimension: top 24 bits mantissa, low byte unit (1 = dp)
            let mantissa = (*packed as i32) >> 8;
            SizeSpec::FixedPx(mantissa.clamp(16, 1200))
        }
        _ => SizeSpec::WrapContent,
    }
}

fn resolve_text_attr(
    elem: &XmlElement,
    attr: &str,
    arsc: Option<&ResourceTable>,
) -> String {
    let Some(a) = elem.attr(attr) else {
        return String::new();
    };
    match &a.value {
        AttrValue::String(s) => s.clone(),
        AttrValue::Reference(id) => arsc
            .and_then(|t| t.resolve_string(*id))
            .unwrap_or_else(|| format!("@0x{id:08x}")),
        _ => a.raw_value.clone().unwrap_or_default(),
    }
}

/// Inflates a decoded Android AXML layout into a `ViewNode` tree with unique control IDs.
pub fn inflate_layout(root: &XmlElement, arsc: Option<&ResourceTable>) -> ViewNode {
    let mut next_id: u16 = 1001;
    inflate_rec(root, arsc, &mut next_id)
}

fn inflate_rec(
    elem: &XmlElement,
    arsc: Option<&ResourceTable>,
    next_id: &mut u16,
) -> ViewNode {
    let control_id = *next_id;
    *next_id = next_id.wrapping_add(1);

    let kind = classify_tag(&elem.name, elem);
    let res_id = elem.attr_u32("id");
    let id_name = res_id.and_then(|id| {
        arsc.and_then(|t| t.entries.get(&id).map(|e| e.name.clone()))
    });

    let mut text = resolve_text_attr(elem, "text", arsc);
    if text.is_empty() {
        if let Some(t) = elem.attr("title") {
            if let AttrValue::String(s) = &t.value {
                text = s.clone();
            } else if let AttrValue::Reference(id) = t.value {
                text = arsc.and_then(|tb| tb.resolve_string(id)).unwrap_or_default();
            }
        }
    }
    if text.is_empty() {
        text = resolve_text_attr(elem, "contentDescription", arsc);
    }
    if text.is_empty() {
        match kind {
            ViewKind::Button => {
                text = id_name.clone().unwrap_or_else(|| "Action".to_string());
            }
            ViewKind::Toolbar => {
                text = id_name.clone().unwrap_or_else(|| "Toolbar".to_string());
            }
            ViewKind::ImageView => {
                text = id_name.clone().unwrap_or_else(|| "[Image]".to_string());
            }
            ViewKind::WebView => {
                text = "[WebView]".to_string();
            }
            _ => {}
        }
    }

    let hint = resolve_text_attr(elem, "hint", arsc);
    let checked = elem.attr_bool("checked").unwrap_or(false);
    // Android visibility: 0=visible, 4/1=invisible, 8/2=gone
    let visible = !matches!(elem.attr_u32("visibility"), Some(1 | 2 | 4 | 8));

    let width_spec = parse_size_spec(elem, "layout_width");
    let height_spec = parse_size_spec(elem, "layout_height");
    let padding = match elem.attr("padding").map(|a| &a.value) {
        Some(AttrValue::Raw(0x05, p)) => ((*p as i32) >> 8).clamp(0, 32),
        _ => 6,
    };
    let margin = 6;

    let children = elem
        .children
        .iter()
        .map(|c| inflate_rec(c, arsc, next_id))
        .collect();

    ViewNode {
        control_id,
        raw_tag: elem.name.clone(),
        res_id,
        id_name,
        kind,
        text,
        hint,
        checked,
        visible,
        width_spec,
        height_spec,
        padding,
        margin,
        rect: Rect::default(),
        children,
    }
}

fn default_height(kind: ViewKind) -> i32 {
    match kind {
        ViewKind::Toolbar => 44,
        ViewKind::Button => 36,
        ViewKind::EditText => 34,
        ViewKind::CheckBox => 28,
        ViewKind::ProgressBar => 22,
        ViewKind::TextView => 26,
        ViewKind::ImageView => 48,
        ViewKind::ListView => 160,
        ViewKind::WebView => 260,
        ViewKind::Container { .. } => 0,
    }
}

/// Computes `(x, y, w, h)` layout rectangles for every node inside `bounds`.
pub fn compute_layout(root: &mut ViewNode, bounds: Rect) {
    root.rect = bounds;
    layout_children(root);
}

fn layout_children(node: &mut ViewNode) {
    let horizontal = matches!(node.kind, ViewKind::Container { horizontal: true });
    let pad = node.padding;
    let inner_x = node.rect.x + pad;
    let inner_y = node.rect.y + pad;
    let inner_w = (node.rect.w - pad * 2).max(20);
    let inner_h = (node.rect.h - pad * 2).max(20);

    let visible_indices: Vec<usize> = node
        .children
        .iter()
        .enumerate()
        .filter(|(_, c)| c.visible)
        .map(|(i, _)| i)
        .collect();
    if visible_indices.is_empty() {
        return;
    }

    if horizontal {
        let gap = 6;
        let count = visible_indices.len() as i32;
        let col_w = ((inner_w - gap * (count - 1)) / count.max(1)).max(40);
        let mut cx = inner_x;
        for idx in visible_indices {
            let child = &mut node.children[idx];
            let h = match child.height_spec {
                SizeSpec::MatchParent => inner_h,
                SizeSpec::FixedPx(px) => px.min(inner_h).max(24),
                SizeSpec::WrapContent => {
                    let dh = default_height(child.kind);
                    if dh == 0 {
                        inner_h
                    } else {
                        dh.min(inner_h)
                    }
                }
            };
            child.rect = Rect {
                x: cx,
                y: inner_y,
                w: col_w,
                h,
            };
            cx += col_w + gap;
            layout_children(child);
        }
    } else {
        let gap = 6;
        let mut cy = inner_y;
        let remaining_bottom = inner_y + inner_h;

        // First compute preferred heights so MatchParent containers share leftover space cleanly
        let mut prefs: Vec<i32> = Vec::with_capacity(visible_indices.len());
        let mut match_count = 0i32;
        let mut fixed_sum = 0i32;
        for &idx in &visible_indices {
            let child = &node.children[idx];
            let is_expand = matches!(child.height_spec, SizeSpec::MatchParent)
                || matches!(child.kind, ViewKind::ListView | ViewKind::WebView);
            if is_expand {
                prefs.push(-1);
                match_count += 1;
            } else {
                let h = match child.height_spec {
                    SizeSpec::FixedPx(px) => px.clamp(22, 320),
                    _ => {
                        let dh = default_height(child.kind);
                        if dh == 0 {
                            (child.children.len() as i32 * 40 + 24).clamp(48, 280)
                        } else {
                            dh
                        }
                    }
                };
                prefs.push(h);
                fixed_sum += h;
            }
        }
        let total_gaps = gap * (visible_indices.len() as i32 - 1).max(0);
        let share = if match_count > 0 {
            ((inner_h - fixed_sum - total_gaps) / match_count).max(48)
        } else {
            0
        };

        for (pos, &idx) in visible_indices.iter().enumerate() {
            let child = &mut node.children[idx];
            let h = if prefs[pos] == -1 {
                share
            } else {
                prefs[pos]
            };
            let w = match child.width_spec {
                SizeSpec::FixedPx(px) => px.min(inner_w).max(40),
                _ => inner_w,
            };
            let max_h = (remaining_bottom - cy).max(20);
            child.rect = Rect {
                x: inner_x,
                y: cy,
                w,
                h: h.min(max_h),
            };
            cy += child.rect.h + gap;
            layout_children(child);
        }
    }
}

/// Counts total inflated nodes for diagnostics/tests.
pub fn count_nodes(node: &ViewNode) -> usize {
    1 + node.children.iter().map(count_nodes).sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use apvm_apk::XmlAttr;

    fn mk(name: &str, attrs: Vec<(&str, AttrValue)>, children: Vec<XmlElement>) -> XmlElement {
        XmlElement {
            name: name.to_string(),
            attrs: attrs
                .into_iter()
                .map(|(k, v)| XmlAttr {
                    name: k.to_string(),
                    res_id: None,
                    raw_value: None,
                    value: v,
                })
                .collect(),
            children,
        }
    }

    #[test]
    fn inflates_and_lays_out_vertical_linear_layout() {
        let xml = mk(
            "LinearLayout",
            vec![
                ("orientation", AttrValue::Int(1)),
                ("layout_width", AttrValue::Int(-1)),
                ("layout_height", AttrValue::Int(-1)),
            ],
            vec![
                mk("TextView", vec![("text", AttrValue::String("Hello".into()))], vec![]),
                mk("EditText", vec![("hint", AttrValue::String("Type here".into()))], vec![]),
                mk("Button", vec![("text", AttrValue::String("OK".into()))], vec![]),
            ],
        );
        let mut root = inflate_layout(&xml, None);
        compute_layout(&mut root, Rect { x: 0, y: 0, w: 400, h: 600 });

        assert_eq!(count_nodes(&root), 4);
        assert_eq!(root.children[0].text, "Hello");
        assert_eq!(root.children[1].hint, "Type here");
        assert_eq!(root.children[2].kind, ViewKind::Button);
        assert!(root.children[0].rect.y < root.children[1].rect.y);
        assert!(root.children[1].rect.y < root.children[2].rect.y);
        assert_eq!(root.children[2].rect.w, 400 - 12);
    }
}
