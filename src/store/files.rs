//! Visible regular files and the images that reference their content objects.

use super::{EntryKind, ImageRecord, Store, tree};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Serialize, Deserialize)]
pub struct ImageFiles {
    pub layers: Vec<FileLayer>,
    pub files: Vec<ImageFile>,
    /// Files with the same set of owners share one list of indexes into `images`.
    pub owner_groups: Vec<Vec<usize>>,
    pub images: Vec<FileImage>,
    /// Uncompressed content bytes, counted once per distinct object.
    pub total_bytes: u64,
    pub shared_bytes: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ImageFile {
    pub path: String,
    pub size: u64,
    pub owners: usize,
    /// Index of the last layer that wrote this path in the selected image.
    pub layer: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FileLayer {
    pub diff_id: String,
    pub created_by: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FileImage {
    pub digest: String,
    pub names: Vec<String>,
}

/// Files visible at the end of this layer that differ from its parent tree.
#[derive(Debug, Serialize, Deserialize)]
pub struct LayerChanges {
    #[serde(flatten)]
    pub layer: FileLayer,
    pub files: Vec<ChangedFile>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    pub change: FileChange,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileChange {
    Added,
    Modified,
}

fn file_layers(record: &ImageRecord) -> impl Iterator<Item = FileLayer> + '_ {
    let history = record
        .history_with_layers()
        .into_iter()
        .filter(|h| !h.empty_layer);
    record
        .diff_ids
        .iter()
        .zip(history)
        .map(|(id, h)| FileLayer {
            diff_id: id.clone(),
            created_by: h.created_by,
        })
}

impl Store {
    pub(super) fn merged_tree(&self, record: &ImageRecord) -> Result<tree::Tree> {
        tree::merge(&self.read_image_layers(record)?)
    }

    fn read_image_layers(&self, record: &ImageRecord) -> Result<Vec<Vec<super::layer::Entry>>> {
        let mut layers = Vec::with_capacity(record.diff_ids.len());
        for id in &record.diff_ids {
            layers.push(self.read_layer_index(id)?.entries);
        }
        Ok(layers)
    }

    /// Replay just this image, retaining the parent entry only for paths the layer writes.
    pub fn image_layer_changes(&self, name: &str) -> Result<Vec<LayerChanges>> {
        let _lock = self.lock(false)?;
        let (_, record) = self.find(name)?;
        let mut tree = tree::Tree::default();
        let mut layers = Vec::with_capacity(record.diff_ids.len());
        for layer in file_layers(&record) {
            let index = self.read_layer_index(&layer.diff_id)?;
            let mut before = BTreeMap::new();
            for entry in &index.entries {
                if !matches!(
                    entry.kind,
                    EntryKind::Dir | EntryKind::Whiteout | EntryKind::Opaque
                ) {
                    let path = entry.path.as_str();
                    before
                        .entry(path)
                        .or_insert_with(|| tree.entries.get(path).cloned());
                }
            }
            tree.apply_layer(&index.entries, |_| {})?;
            let files = before
                .into_iter()
                .filter_map(|(path, old)| {
                    let new = tree.entries.get(path)?;
                    if new.kind == EntryKind::Dir || old.as_ref() == Some(new) {
                        return None;
                    }
                    let change = if old.is_some() {
                        FileChange::Modified
                    } else {
                        FileChange::Added
                    };
                    Some(ChangedFile {
                        path: format!("/{path}"),
                        change,
                    })
                })
                .collect();
            layers.push(LayerChanges { layer, files });
        }
        Ok(layers)
    }

    /// Read layer indexes only. Compressed images need no mount or decompression.
    pub fn image_files(&self, name: &str) -> Result<ImageFiles> {
        let _lock = self.lock(false)?;
        let (_, selected) = self.find(name)?;
        let mut names = HashMap::<String, Vec<String>>::new();
        for (name, reference) in self.read_refs()? {
            names.entry(reference.digest).or_default().push(name);
        }
        let mut image = |digest: String| FileImage {
            names: names.remove(&digest).unwrap_or_default(),
            digest,
        };
        let mut images = vec![image(selected.digest.clone())];
        let mut objects = HashMap::new();
        let mut files = Vec::new();
        let mut owners = Vec::new();
        let mut source_layers = HashMap::new();
        let selected_tree =
            tree::merge_tracking_files(&self.read_image_layers(&selected)?, |path, layer| {
                source_layers.insert(path.to_owned(), layer);
            })?;
        for (path, entry) in selected_tree.entries {
            if let EntryKind::File { object, size } = entry.kind {
                let index = *objects.entry(object).or_insert_with(|| {
                    let index = owners.len();
                    owners.push((size, vec![0]));
                    index
                });
                files.push(ImageFile {
                    path: format!("/{path}"),
                    size,
                    owners: index,
                    layer: source_layers[&path],
                });
            }
        }

        // Initially a row points to its object. At the end it points to its owner group.
        if !objects.is_empty() {
            for digest in self.image_digests()? {
                if digest == selected.digest {
                    continue;
                }
                let record = self.read_record(&digest)?;
                let image_index = images.len();
                let mut used = false;
                for entry in self.merged_tree(&record)?.entries.into_values() {
                    if let EntryKind::File { object, .. } = entry.kind
                        && let Some(&index) = objects.get(&object)
                        && owners[index].1.last() != Some(&image_index)
                    {
                        owners[index].1.push(image_index);
                        used = true;
                    }
                }
                if used {
                    images.push(image(digest));
                }
            }
        }
        let mut groups = HashMap::new();
        let mut owner_groups = Vec::new();
        let mut group_ids = Vec::with_capacity(owners.len());
        let mut total_bytes = 0;
        let mut shared_bytes = 0;
        for (size, members) in owners {
            total_bytes += size;
            if members.len() > 1 {
                shared_bytes += size;
            }
            let group = *groups.entry(members).or_insert_with_key(|members| {
                owner_groups.push(members.clone());
                owner_groups.len() - 1
            });
            group_ids.push(group);
        }
        for file in &mut files {
            file.owners = group_ids[file.owners];
        }
        let layers = file_layers(&selected).collect();
        Ok(ImageFiles {
            layers,
            files,
            owner_groups,
            images,
            total_bytes,
            shared_bytes,
        })
    }
}
