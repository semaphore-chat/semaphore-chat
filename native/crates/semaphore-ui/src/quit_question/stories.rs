//! The quit question's story. Desktop and phone widths come from the review's sizes.

use crate::dms::stories::dialog_framed;
use crate::stories::Story;
use gpui_kit::*;

struct Question(&'static str);

impl Render for Question {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        super::quit_question(self.0, |_, _| {}, |_, _| {})
    }
}

pub fn stories() -> Vec<Story> {
    use semaphore_core::wording::{CLIP_NOT_UPLOADED, UPLOAD_RUNNING};
    vec![
        Story::new("quit-while-uploading", |_, _, cx| {
            dialog_framed(cx.new(|_| Question(UPLOAD_RUNNING)).into(), cx)
        }),
        Story::new("quit-clip-not-uploaded", |_, _, cx| {
            dialog_framed(cx.new(|_| Question(CLIP_NOT_UPLOADED)).into(), cx)
        }),
    ]
}
