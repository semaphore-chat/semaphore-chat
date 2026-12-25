//! The quit question's story. Desktop and phone widths come from the review's sizes.

use crate::dms::stories::dialog_framed;
use crate::stories::Story;
use gpui_kit::*;

struct Question;

impl Render for Question {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        super::quit_question(|_, _| {}, |_, _| {})
    }
}

pub fn stories() -> Vec<Story> {
    vec![Story::new("quit-while-uploading", |_, _, cx| {
        dialog_framed(cx.new(|_| Question).into(), cx)
    })]
}
