use super::Code;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope,
};
use gpui_kit::{App, AppContext, Context, FontWeight, HighlightStyle, SharedString, Window, rgb};
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Copy, Default)]
struct Style {
    color: u8,
    bold: bool,
}

impl Style {
    fn apply(&mut self, params: &str) {
        for code in params.split(';') {
            match code.parse::<u8>() {
                Ok(0) => *self = Self::default(),
                Ok(1) => self.bold = true,
                Ok(22) => self.bold = false,
                Ok(n @ (30..=37 | 90..=97)) => self.color = n,
                Ok(39) => self.color = 0,
                _ if code.is_empty() => *self = Self::default(),
                _ => {}
            }
        }
    }

    fn highlight(self, dark: bool) -> HighlightStyle {
        let palette = if dark {
            [
                0xa7aec1, 0xff8895, 0x54d9ac, 0xffcb70, 0x79baff, 0xd7a0fc, 0x67dce8, 0xffffff,
            ]
        } else {
            [
                0x596178, 0xb42339, 0x006c50, 0x865800, 0x1857ae, 0x8839a1, 0x006d80, 0x252831,
            ]
        };
        HighlightStyle {
            color: (self.color != 0).then(|| rgb(palette[usize::from(self.color % 10)]).into()),
            font_weight: self.bold.then_some(FontWeight::BOLD),
            ..Default::default()
        }
    }
}

#[derive(Clone)]
struct Console {
    changes: Rc<[(usize, Style)]>,
    dark: bool,
}

impl InputHighlighter for Console {
    fn language(&self) -> SharedString {
        "console".into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        _: &Rope,
        _: bool,
        _: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        self.dark = cx.theme().is_dark();
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        vec![]
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut spans = Vec::new();
        let mut start = range.start;
        let mut i = self.changes.partition_point(|(offset, _)| *offset <= start);
        while start < range.end {
            let end = self
                .changes
                .get(i)
                .map_or(range.end, |(offset, _)| range.end.min(*offset));
            if start < end {
                spans.push((start..end, self.changes[i - 1].1.highlight(self.dark)));
            }
            start = end;
            i += 1;
        }
        spans
    }
}

pub fn console(command: &str, trace: &str, failed: bool, w: &mut Window, cx: &mut App) -> Code {
    let mut text = format!("{command}\n\n");
    let mut style = Style::default();
    let mut changes = vec![(0, style)];
    let plain =
        hurlui_core::runner::console_text(&trace.replace("\r\n", "\n"), |offset, params| {
            style.apply(params);
            changes.push((text.len() + offset, style));
        });
    text.push_str(&plain);
    let syntax = Console {
        changes: changes.into(),
        dark: cx.theme().is_dark(),
    };
    cx.new(|cx| {
        let mut state = EditorState::new(w, cx)
            .language("console")
            .scroll_beyond_last_line(Some(0))
            .default_value(text);
        state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(syntax.clone()))), cx);
        if failed {
            let end = state.text().len();
            state.set_selected_range(end..end, cx);
        }
        state
    })
}
