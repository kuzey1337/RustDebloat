use crate::cleanup::format_size;
use crate::ui::Item;
use crate::{c, cf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Deed {
    Install,
    Update,
    Uninstall,
    Delete,
    StartupOff,
    StartupOn,
    FeatureOn,
    FeatureOff,
    Apply,
    Undo,
    Mixed,
}

impl Deed {
    pub fn of(k: &Item) -> Deed {
        match k.kind {
            "install" => Deed::Install,
            "update" => Deed::Update,
            "app" | "program" | "portable" => Deed::Uninstall,
            "cleanup" => Deed::Delete,
            "startup" if k.applied => Deed::StartupOn,
            "startup" => Deed::StartupOff,
            "setting" if k.applied => Deed::Undo,
            "feature" if k.applied => Deed::FeatureOff,
            "feature" => Deed::FeatureOn,
            _ => Deed::Apply,
        }
    }

    pub fn common<'a>(l: impl Iterator<Item = &'a Item>) -> Deed {
        let mut l = l.map(Deed::of);
        let first = l.next().unwrap_or(Deed::Mixed);
        if l.all(|d| d == first) { first } else { Deed::Mixed }
    }

    pub fn verb(self) -> &'static str {
        match self {
            Deed::Install => c!("Install"),
            Deed::Update => c!("Update"),
            Deed::Uninstall => c!("Uninstall"),
            Deed::Delete => c!("Delete"),
            Deed::StartupOff | Deed::FeatureOff => c!("Turn off"),
            Deed::StartupOn | Deed::FeatureOn => c!("Turn on"),
            Deed::Undo => c!("Undo"),
            Deed::Apply | Deed::Mixed => c!("Apply"),
        }
    }

    pub fn running(self) -> &'static str {
        match self {
            Deed::Install => c!("Installing apps"),
            Deed::Update => c!("Updating apps"),
            Deed::Uninstall => c!("Uninstalling"),
            Deed::Delete => c!("Deleting"),
            Deed::StartupOff | Deed::FeatureOff => c!("Turning off"),
            Deed::StartupOn | Deed::FeatureOn => c!("Turning on"),
            Deed::Undo => c!("Undoing"),
            Deed::Apply | Deed::Mixed => c!("Applying"),
        }
    }

    pub fn label(self, n: usize, size: u64) -> String {
        match self {
            Deed::Install => cf!("Install {0} app|Install {0} apps", n),
            Deed::Update => cf!("Update {0} app|Update {0} apps", n),
            Deed::Uninstall => cf!("Uninstall {0} app|Uninstall {0} apps", n),
            Deed::Delete if size > 0 => cf!("Delete {0}", format_size(size)),
            Deed::Delete => c!("Delete").into(),
            Deed::StartupOff => cf!("Turn off {0} program|Turn off {0} programs", n),
            Deed::StartupOn => cf!("Turn on {0} program|Turn on {0} programs", n),
            Deed::Undo => cf!("Undo {0} setting|Undo {0} settings", n),
            Deed::FeatureOn => cf!("Turn on {0} feature|Turn on {0} features", n),
            Deed::FeatureOff => cf!("Turn off {0} feature|Turn off {0} features", n),
            Deed::Apply => cf!("Apply {0} setting|Apply {0} settings", n),
            Deed::Mixed => cf!("Apply {0} change|Apply {0} changes", n),
        }
    }

    pub fn title(self, name: &str) -> String {
        match self {
            Deed::Install => cf!("Install {0}", name),
            Deed::Update => cf!("Update {0}", name),
            Deed::Uninstall => cf!("Uninstall {0}", name),
            Deed::StartupOff | Deed::FeatureOff => cf!("Turn off {0}", name),
            Deed::StartupOn | Deed::FeatureOn => cf!("Turn on {0}", name),
            Deed::Undo => cf!("Undo: {0}", name),
            _ => name.into(),
        }
    }

    pub fn done(self, n: usize) -> String {
        match self {
            Deed::Install => cf!("{0} app installed|{0} apps installed", n),
            Deed::Update => cf!("{0} app updated|{0} apps updated", n),
            Deed::Uninstall => cf!("{0} app uninstalled|{0} apps uninstalled", n),
            Deed::Delete => c!("Cleanup finished").into(),
            Deed::StartupOff => cf!("{0} program turned off|{0} programs turned off", n),
            Deed::StartupOn => cf!("{0} program turned on|{0} programs turned on", n),
            Deed::Undo => cf!("{0} setting undone|{0} settings undone", n),
            Deed::Apply => cf!("{0} setting applied|{0} settings applied", n),
            _ => cf!("{0} change made|{0} changes made", n),
        }
    }
}
