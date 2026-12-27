//! The story registry. A story is a view plus the data it shows. Each feature directory has its
//! own `stories()`, so units add stories without touching this file or each other's.

use gpui_kit::*;
use semaphore_core::platform::CoreError;
use semaphore_core::scenario::{self, ScenarioViews};
use semaphore_design::{Intensity, Mode};
use std::path::PathBuf;

/// Puts a story on the light theme: the dark-teal-minimal look is the UI review's default, so a
/// few stories state the other mode explicitly for the same screens.
pub fn light_theme(cx: &mut App) {
    crate::theme::apply(
        crate::theme::ThemeInput::new(crate::theme::DEFAULT_BASE, Mode::Light, Intensity::Minimal),
        cx,
    );
}

pub type BuildStory = fn(&StoryEnv, &mut Window, &mut App) -> AnyView;

pub struct Story {
    pub name: &'static str,
    pub build: BuildStory,
}

impl Story {
    pub fn new(name: &'static str, build: BuildStory) -> Self {
        Self { name, build }
    }
}

/// What a story may read.
pub struct StoryEnv {
    /// `native/fixtures/scenarios`, from unit U3.
    pub scenarios_dir: PathBuf,
}

impl StoryEnv {
    /// Loads `fixtures/scenarios/<name>.json` as view models.
    pub fn scenario(&self, name: &str) -> Result<ScenarioViews, CoreError> {
        let path = self.scenarios_dir.join(format!("{name}.json"));
        let json = std::fs::read_to_string(&path).map_err(|error| CoreError::Failed {
            message: format!("{}: {error}", path.display()),
        })?;
        scenario::from_json(&json)
    }
}

pub fn all() -> Vec<Story> {
    [
        crate::about::stories(),
        crate::shell::stories(),
        crate::theme::stories(),
        crate::kit::stories(),
        crate::auth::stories(),
        crate::nav::stories(),
        crate::messages::stories(),
        crate::composer::stories(),
        crate::voice::stories(),
        crate::emoji::stories(),
        crate::panel::stories(),
        crate::thread::stories(),
        crate::dms::stories(),
        crate::friends::stories(),
        crate::notifications::stories(),
        crate::profile::stories(),
        crate::settings::stories(),
        crate::home::stories(),
        crate::player::stories(),
        crate::replay::stories(),
        crate::community_settings::stories(),
        crate::roles::stories(),
        crate::moderation::stories(),
        crate::admin::stories(),
        crate::gifs::stories(),
        crate::shortcuts::stories(),
        crate::crash_notice::stories(),
        crate::quit_question::stories(),
        crate::downloads::stories(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn find(name: &str) -> Option<Story> {
    all().into_iter().find(|story| story.name == name)
}

/// The window's root: draws whatever the story built, under the window's behaviour host (as
/// the app's windows), so a story's overlays are layers of the stack.
pub struct StoryRoot {
    pub view: AnyView,
}

impl Render for StoryRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::kit::BehaviourRoot::new(self.view.clone())
    }
}

/// Servers for the stories of several: named, in the states given, in order. With `long`, the
/// second has a name no row holds. Every server holds the same ids.
pub(crate) fn story_servers(
    states: &[semaphore_core::servers::merge::ServerState],
    long: bool,
) -> Vec<(
    semaphore_core::servers::merge::ServerStatus,
    crate::kit::ServerMark,
)> {
    const NAMES: [&str; 5] = ["moss.social", "Harbor", "Attic", "Studio", "Family"];
    const LONG: &str = "The server with a name far longer than its row can hold";
    states
        .iter()
        .enumerate()
        .map(|(index, &state)| {
            let name = if long && index == 1 {
                LONG
            } else {
                NAMES[index % NAMES.len()]
            };
            let status = semaphore_core::servers::merge::ServerStatus {
                id: semaphore_core::servers::ServerId::try_from(format!("{:016x}", index + 1))
                    .expect("an id"),
                name: name.to_owned(),
                state,
                notifications: true,
            };
            let mark = crate::kit::ServerMark {
                name: name.to_owned().into(),
                index,
            };
            (status, mark)
        })
        .collect()
}
