use super::{Document, Tab, Target, Workspace, model};
use hurlui_core::collection::Collection;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

#[derive(Default)]
pub(super) struct Inventory {
    items: HashMap<String, Target>,
    variables: HashSet<String>,
}

impl Inventory {
    // Losing the last Hurl file must not remove its parent while the collection is open.
    pub(super) fn folders(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.items.iter().filter_map(|(path, target)| match target {
            Target::Folder => Some(PathBuf::from(path)),
            _ => None,
        })
    }
}

pub(super) fn removed_items(mut previous: Inventory, current: Option<&Collection>) -> Inventory {
    if let Some(folder) = current {
        model::visit_items(&folder.children, &mut |path, _| {
            previous.items.remove(path);
        });
        for file in &folder.environments {
            previous.variables.remove(&file.path);
        }
    }
    // A skipped or unreadable item is not necessarily gone.
    previous
        .items
        .retain(|path, _| matches!(Path::new(path).try_exists(), Ok(false)));
    previous
        .variables
        .retain(|path| matches!(Path::new(path).try_exists(), Ok(false)));
    previous
}

impl Workspace {
    pub(super) fn inventory(&self, root: &str) -> Inventory {
        let mut previous = Inventory::default();
        if let Some(items) = self.settings.missing_items.get(root) {
            for (path, target) in items {
                if matches!(target, Target::File | Target::Folder)
                    && path != root
                    && Path::new(path).strip_prefix(root).is_ok_and(|p| {
                        p.components()
                            .all(|part| matches!(part, Component::Normal(_)))
                    })
                {
                    previous.items.insert(path.clone(), *target);
                    // A folder with no remaining Hurl files may be omitted by the scan.
                    for parent in Path::new(path)
                        .ancestors()
                        .skip(1)
                        .take_while(|p| *p != Path::new(root))
                    {
                        previous
                            .items
                            .insert(parent.display().to_string(), Target::Folder);
                    }
                }
            }
        }
        if let Some(folder) = self.folders.get(root) {
            model::visit_items(&folder.children, &mut |path, target| {
                previous.items.insert(path.to_owned(), target);
            });
            for file in &folder.environments {
                if !self.settings.hidden_variable_files.contains(&file.path) {
                    previous.variables.insert(file.path.clone());
                }
            }
        }
        previous
    }

    pub(super) fn update_missing(&mut self, root: &str, changes: Inventory, root_missing: bool) {
        let mut changed = false;
        if !root_missing {
            if let Some(hidden) = self.settings.hidden_runner_items.get_mut(root) {
                let before = hidden.len();
                hidden.retain(|path| changes.items.contains_key(path));
                changed = hidden.len() != before;
                if hidden.is_empty() {
                    self.settings.hidden_runner_items.remove(root);
                }
            }
            if changes.items.is_empty() {
                changed |= self.settings.missing_items.remove(root).is_some();
            } else if self.settings.missing_items.get(root) != Some(&changes.items) {
                self.settings
                    .missing_items
                    .insert(root.to_owned(), changes.items);
                changed = true;
            }
        }
        for path in changes.variables {
            if !self.settings.hidden_variable_files.contains(&path) {
                self.mark_variable_missing(path);
                changed = true;
            }
        }
        if changed {
            self.persist();
        }
        for i in (0..self.tabs.len()).rev() {
            let tab = &self.tabs[i];
            if tab.root != root || !self.path_missing(tab) {
                continue;
            }
            self.revisions.remove(&tab.path);
            if matches!(tab.document, Document::Entry(_))
                && !tab.dirty.get()
                && tab.running.is_none()
            {
                self.remove_tab(i);
            }
        }
    }

    pub(super) fn path_missing(&self, tab: &Tab) -> bool {
        self.missing_roots.contains(&tab.root)
            || self
                .settings
                .missing_items
                .get(&tab.root)
                .is_some_and(|paths| paths.contains_key(&tab.path))
    }

    pub(super) fn missing_target(&self, tab: &Tab) -> Option<Target> {
        if let Document::Missing(_, target) = tab.document {
            return Some(target);
        }
        if tab.dirty.get() || tab.running.is_some() || !self.path_missing(tab) {
            return None;
        }
        match tab.document {
            Document::File(_) => Some(Target::File),
            Document::Runner => Some(Target::Folder),
            Document::Options(_) => Some(
                self.settings
                    .missing_items
                    .get(&tab.root)
                    .and_then(|items| items.get(&tab.path))
                    .copied()
                    .unwrap_or(Target::Folder),
            ),
            _ => None,
        }
    }
}
