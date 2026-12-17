use rtools_plugin_sdk::panel::{ButtonVariant, NodeStyle, PanelNode, col, row};

pub const ERR_COLOR: &str = "#dc2626";
pub const OK_COLOR: &str = "#16a34a";

fn text_node(s: String, sm: bool, semibold: bool, muted: bool, mono: bool, truncate: bool, color: Option<String>, w_fill: bool) -> PanelNode {
    PanelNode::Text {
        text: s,
        sm,
        semibold,
        medium: false,
        muted,
        mono,
        truncate,
        color,
        align: None,
        w: None,
        w_fill,
    }
}

pub fn muted(s: impl Into<String>) -> PanelNode {
    text_node(s.into(), true, false, true, false, false, None, false)
}

pub fn muted_fill(s: impl Into<String>) -> PanelNode {
    text_node(s.into(), true, false, true, false, false, None, true)
}

pub fn mono(s: impl Into<String>) -> PanelNode {
    text_node(s.into(), true, false, false, true, false, None, true)
}

pub fn error_line(msg: impl Into<String>) -> PanelNode {
    text_node(msg.into(), true, false, false, false, false, Some(ERR_COLOR.into()), false)
}

pub fn ok_line(msg: impl Into<String>) -> PanelNode {
    text_node(msg.into(), true, false, false, false, false, Some(OK_COLOR.into()), false)
}

pub fn button(id: impl Into<String>, label: impl Into<String>, variant: ButtonVariant, value: Option<String>, w_fill: bool) -> PanelNode {
    PanelNode::Button {
        id: id.into(),
        label: label.into(),
        value,
        variant,
        small: true,
        w: None,
        h: None,
        w_fill,
        bg: None,
        hover_bg: None,
        text_color: None,
        disabled: false,
    }
}

pub fn btn(id: impl Into<String>, label: impl Into<String>) -> PanelNode {
    button(id, label, ButtonVariant::Outline, None, false)
}

pub fn primary_btn(id: impl Into<String>, label: impl Into<String>) -> PanelNode {
    button(id, label, ButtonVariant::Primary, None, false)
}

pub fn tab_btn(id: impl Into<String>, label: impl Into<String>, active: bool) -> PanelNode {
    button(
        id,
        label,
        if active { ButtonVariant::Primary } else { ButtonVariant::Ghost },
        None,
        false,
    )
}

pub fn copy_btn(value: impl Into<String>) -> PanelNode {
    copy_btn_with_value("copy", "复制", Some(value.into()))
}

pub fn copy_btn_id(id: impl Into<String>, label: impl Into<String>, value: Option<String>) -> PanelNode {
    copy_btn_with_value(id, label, value)
}

fn copy_btn_with_value(id: impl Into<String>, label: impl Into<String>, value: Option<String>) -> PanelNode {
    PanelNode::Button {
        id: id.into(),
        label: label.into(),
        value,
        variant: ButtonVariant::Ghost,
        small: true,
        w: None,
        h: None,
        w_fill: false,
        bg: None,
        hover_bg: None,
        text_color: None,
        disabled: false,
    }
}

pub fn copy_output_btn() -> PanelNode {
    button("copy_output", "复制结果", ButtonVariant::Primary, None, false)
}

pub fn select(id: impl Into<String>, selected: usize, options: &[String], w: Option<f32>) -> PanelNode {
    PanelNode::Select {
        id: id.into(),
        selected,
        options: options.to_vec(),
        small: true,
        w,
    }
}

pub fn checkbox(id: impl Into<String>, checked: bool, label: impl Into<String>) -> PanelNode {
    PanelNode::Checkbox {
        id: id.into(),
        checked,
        label: label.into(),
        value: None,
    }
}

pub fn input(id: impl Into<String>, value: impl Into<String>, rev: u64, placeholder: impl Into<String>) -> PanelNode {
    PanelNode::TextInput {
        id: id.into(),
        value: value.into(),
        rev,
        placeholder: placeholder.into(),
        password: false,
        revealable: false,
        small: true,
        w: None,
        w_fill: true,
    }
}

pub fn input_w(id: impl Into<String>, value: impl Into<String>, rev: u64, placeholder: impl Into<String>, w: f32) -> PanelNode {
    PanelNode::TextInput {
        id: id.into(),
        value: value.into(),
        rev,
        placeholder: placeholder.into(),
        password: false,
        revealable: false,
        small: true,
        w: Some(w),
        w_fill: false,
    }
}

pub fn area(id: impl Into<String>, value: impl Into<String>, rev: u64, placeholder: impl Into<String>) -> PanelNode {
    PanelNode::TextArea {
        id: id.into(),
        value: value.into(),
        rev,
        placeholder: placeholder.into(),
        mono: true,
        read_only: false,
        w_fill: true,
        h_fill: true,
    }
}

pub fn output_area(id: impl Into<String>, value: impl Into<String>, placeholder: impl Into<String>) -> PanelNode {
    PanelNode::TextArea {
        id: id.into(),
        value: value.into(),
        rev: 0,
        placeholder: placeholder.into(),
        mono: true,
        read_only: true,
        w_fill: true,
        h_fill: true,
    }
}

pub fn row_wrap(children: Vec<PanelNode>) -> PanelNode {
    row(
        NodeStyle::default().w_fill().gap(6.0).items_center(),
        children,
    )
}

pub fn flow(children: Vec<PanelNode>) -> PanelNode {
    PanelNode::Flow {
        gap: Some(6.0),
        w_fill: true,
        children,
    }
}

pub fn scroll_fill(child: PanelNode) -> PanelNode {
    PanelNode::Scroll {
        fill: true,
        child: Box::new(child),
    }
}

pub fn col_fill(gap: f32, children: Vec<PanelNode>) -> PanelNode {
    col(NodeStyle::default().fill().gap(gap), children)
}

pub fn card(children: Vec<PanelNode>) -> PanelNode {
    col(
        NodeStyle::default().w_fill().gap(6.0).px(12.0).py(10.0).bg("surface").rounded("lg"),
        children,
    )
}

pub fn kv_row(label: &str, value: &str, copyable: bool) -> PanelNode {
    let mut children = vec![
        PanelNode::Text {
            text: label.to_string(),
            sm: true,
            semibold: false,
            medium: false,
            muted: true,
            mono: false,
            truncate: false,
            color: None,
            align: None,
            w: Some(96.0),
            w_fill: false,
        },
        text_node(value.to_string(), true, false, false, true, false, None, true),
    ];
    if copyable && !value.is_empty() {
        children.push(copy_btn(value.to_string()));
    }
    row(
        NodeStyle::default().w_fill().gap(8.0).items_center().px(12.0).py(7.0).bg("surface").rounded("lg"),
        children,
    )
}

pub fn section_title(s: impl Into<String>) -> PanelNode {
    text_node(s.into(), true, true, false, false, false, None, false)
}

pub fn spacer() -> PanelNode {
    PanelNode::Spacer
}
