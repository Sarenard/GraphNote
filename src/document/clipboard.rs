use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::board::{coordinates::WorldPoint, items::Item};

use super::Document;

const PREFIX: &str = "NotesGraph:1\n";

pub fn is_selection(text: &str) -> bool {
    text.starts_with(PREFIX)
}

#[derive(Serialize, Deserialize)]
struct Clipboard<T> {
    file: PathBuf,
    items: T,
}

pub fn copy(file: &Path, items: Vec<&Item>) -> serde_json::Result<String> {
    let payload = Clipboard {
        file: file.to_owned(),
        items,
    };
    Ok(format!("{PREFIX}{}", serde_json::to_string(&payload)?))
}

pub fn paste(
    text: &str,
    file: &Path,
    document: &Document,
    at: &WorldPoint,
) -> Result<Option<Vec<Item>>, String> {
    let Some(text) = text.strip_prefix(PREFIX) else {
        return Ok(None);
    };
    let Clipboard {
        file: origin,
        mut items,
    }: Clipboard<Vec<Item>> = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if !origin.is_absolute() || items.iter().any(|item| !item.is_valid()) {
        return Err("La sélection copiée contient des objets invalides.".into());
    }
    let Some(first) = items.first() else {
        return Ok(Some(items));
    };
    let delta = at.difference(first.position().anchor());
    let mut groups = BTreeMap::new();
    let mut next = None;
    for item in &mut items {
        if let Item::Grouped { id, .. } = item {
            let fresh = match groups.get(id) {
                Some(&fresh) => fresh,
                None => {
                    let fresh = next
                        .unwrap_or_else(|| document.active().last_group_id())
                        .checked_add(1)
                        .ok_or("Impossible d’ajouter un identifiant de groupe.")?;
                    next = Some(fresh);
                    groups.insert(*id, fresh);
                    fresh
                }
            };
            *id = fresh;
        }
        if let Item::Link(link) = item.content_mut()
            && link.target.file.is_none()
        {
            if origin != file {
                link.target.file = Some(origin.clone());
            } else if !document.contains(link.target.id) {
                return Err("Un tableau lié dans la sélection copiée est introuvable.".into());
            }
        }
        item.move_from(&item.position(), &delta);
        if !item.is_valid() {
            return Err("La sélection est trop éloignée pour être collée ici.".into());
        }
    }
    Ok(Some(items))
}
