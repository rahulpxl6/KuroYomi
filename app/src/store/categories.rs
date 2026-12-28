//! Library categories, legacy order-to-ID migration, UID generation, and sync adoption.

use super::*;

#[derive(Clone, Debug)]
pub struct CategoryUndo {
    pub category: Category,
    series_keys: Vec<(String, String)>,
    was_nsfw: bool,
    was_hidden: bool,
    was_auto_del_excluded: bool,
    was_paused: bool,
    was_auto_dl: bool,
    was_default: bool,
    was_start_on: bool,
    library_view: Option<CategoryView>,
}

impl Store {
    pub(super) fn migrate_legacy_category_ids(data: &mut Data) {
        if data.categories.is_empty()
            || !data.categories.iter().all(|category| category.id == 0)
        {
            return;
        }

        let mut category_ids = HashMap::new();

        for category in &mut data.categories {
            category.id = category.order + 1;
            category_ids.insert(category.order, category.id);
        }

        let category_orders: HashMap<i64, i64> = data
            .categories
            .iter()
            .map(|category| (category.id, category.order))
            .collect();

        // Convert the series' category references from orders to IDs.
        for series in &mut data.series {
            let series = Arc::make_mut(series);
            series.categories = series
                .categories
                .iter()
                .filter_map(|order| category_ids.get(order).copied())
                .collect();

            // Convert category references in the previous sync snapshots too.
            if let Some(meta) = &mut series.sync {
                meta.sent.categories = meta
                    .sent
                    .categories
                    .iter()
                    .filter_map(|order| category_ids.get(order).copied())
                    .collect();

                meta.sent.category_orders = meta.sent.categories
                    .iter()
                    .filter_map(|id| category_orders.get(id).copied())
                    .collect();
            }

            if let Some(meta) = &mut series.sync1 {
                meta.sent.categories = meta
                    .sent
                    .categories
                    .iter()
                    .filter_map(|order| category_ids.get(order).copied())
                    .collect();

                meta.sent.category_orders = meta.sent.categories
                    .iter()
                    .filter_map(|id| category_orders.get(id).copied())
                    .collect();
            }
        }

        // Convert NSFW category preferences.
        data.prefs.nsfw_categories = data
            .prefs
            .nsfw_categories
            .iter()
            .filter_map(|order| category_ids.get(order).copied())
            .collect();
    }

    /// In display order.
    pub fn categories(&self) -> Vec<Category> {
        let mut list = self.data.categories.clone();
        list.sort_by_key(|c| c.order);
        list
    }

    fn get_new_category_id(&self) -> i64 {
        self.data.categories.iter().map(|c| c.id).max().unwrap_or(0) + 1
    }

    pub(super) fn new_category_uid(&self) -> i64 {
        loop {
            let mut buf = [0u8; 8];
            if getrandom::fill(&mut buf).is_err() {
                let base = now_ms().wrapping_abs() ^ ((std::process::id() as i64) << 20);
                let mut candidate = base.max(1);
                while self.data.categories.iter().any(|c| c.uid == candidate) {
                    candidate = candidate.saturating_add(1);
                }
                return candidate;
            }
            let uid = (i64::from_le_bytes(buf) & 0x7fff_ffff_ffff_ffff).max(1);
            if !self.data.categories.iter().any(|c| c.uid == uid) {
                return uid;
            }
        }
    }

    pub fn add_category(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() || self.data.categories.iter().any(|c| c.name.eq_ignore_ascii_case(name)) {
            return;
        }
        // A deleted name can be reused.
        self.data.deleted_categories.retain(|n| *n != name.to_lowercase());
        let id = self.get_new_category_id();
        let order = self.data.categories.iter().map(|c| c.order).max().map_or(1, |o| o + 1);
        // Mihon gives each category a random uid for sync to match on.
        let uid = self.new_category_uid();
        self.data.categories.push(Category { id, name: name.into(), order, flags: 0, uid, version: 1, modified: 0 });
        self.data.categories_changed = true;
        self.bump_library_gen();
        self.save_meta(cx);
        cx.notify();
    }

    pub fn rename_category(&mut self, id: i64, name: &str, cx: &mut Context<Self>) -> bool {
        let name = name.trim();
        let lower = name.to_lowercase();
        if name.is_empty() || self.data.categories.iter().any(|c| c.id != id && c.name.to_lowercase() == lower) {
            return false;
        }
        let Some(c) = self.data.categories.iter_mut().find(|c| c.id == id) else { return false };
        if c.name == name {
            return false;
        }
        c.name = name.into();
        c.modified = 0;
        self.data.categories_changed = true;
        self.bump_library_gen();
        self.save_meta(cx);
        cx.notify();
        true
    }

    pub fn default_category_ids(&self) -> Vec<i64> {
        self.data
            .prefs
            .default_category
            .filter(|id| self.data.categories.iter().any(|c| c.id == *id))
            .into_iter()
            .collect()
    }

    pub fn remove_category_undoable(&mut self, id: i64, cx: &mut Context<Self>) -> Option<CategoryUndo> {
        let undo = self.snapshot_and_drop_category(id)?;
        self.series_dirty_all = true;
        self.save_meta(cx);
        cx.notify();
        Some(undo)
    }

    pub(crate) fn snapshot_and_drop_category(&mut self, id: i64) -> Option<CategoryUndo> {
        let category = self.data.categories.iter().find(|c| c.id == id)?.clone();
        let series_keys = self
            .by_category(id)
            .into_iter()
            .map(|s| (s.source.clone(), s.url().to_string()))
            .collect();
        let undo = CategoryUndo {
            was_nsfw: self.data.prefs.nsfw_categories.contains(&id),
            was_hidden: self.data.prefs.hidden_categories.contains(&id),
            was_auto_del_excluded: self.data.prefs.auto_delete_excluded_cats.contains(&id),
            was_paused: self.data.prefs.paused_categories.contains(&id),
            was_auto_dl: self.data.prefs.auto_categories.contains(&id),
            was_default: self.data.prefs.default_category == Some(id),
            was_start_on: self.data.prefs.start_on == id.to_string(),
            library_view: self.data.prefs.library_options.categories.get(&id).cloned(),
            category,
            series_keys,
        };
        self.drop_category(id);
        Some(undo)
    }

    pub fn restore_category(&mut self, undo: CategoryUndo, cx: &mut Context<Self>) -> bool {
        if !self.apply_restore_category(undo) {
            return false;
        }
        self.series_dirty_all = true;
        self.save_meta(cx);
        cx.notify();
        true
    }

    pub(crate) fn apply_restore_category(&mut self, mut undo: CategoryUndo) -> bool {
        if self
            .data
            .categories
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&undo.category.name))
        {
            return false;
        }
        let target_id = if self.data.categories.iter().any(|c| c.id == undo.category.id) {
            self.get_new_category_id()
        } else {
            undo.category.id
        };
        undo.category.id = target_id;
        undo.category.modified = 0;
        if undo.category.uid != 0 {
            self.data.deleted_category_uids.retain(|u| *u != undo.category.uid);
        }
        let lower = undo.category.name.to_lowercase();
        self.data.deleted_categories.retain(|n| *n != lower);
        self.data.categories.push(undo.category);
        self.data.categories.sort_by_key(|c| c.order);
        for (i, c) in self.data.categories.iter_mut().enumerate() {
            c.order = i as i64;
        }
        for (src, url) in undo.series_keys {
            let positions = self.ensure_indices().positions(&src, &url);
            for ix in positions {
                if !self.data.series[ix].categories.contains(&target_id) {
                    Arc::make_mut(&mut self.data.series[ix]).categories.push(target_id);
                }
            }
        }
        if undo.was_nsfw && !self.data.prefs.nsfw_categories.contains(&target_id) {
            self.data.prefs.nsfw_categories.push(target_id);
        }
        if undo.was_hidden && !self.data.prefs.hidden_categories.contains(&target_id) {
            self.data.prefs.hidden_categories.push(target_id);
        }
        if undo.was_auto_del_excluded && !self.data.prefs.auto_delete_excluded_cats.contains(&target_id) {
            self.data.prefs.auto_delete_excluded_cats.push(target_id);
        }
        if undo.was_paused && !self.data.prefs.paused_categories.contains(&target_id) {
            self.data.prefs.paused_categories.push(target_id);
        }
        if undo.was_auto_dl && !self.data.prefs.auto_categories.contains(&target_id) {
            self.data.prefs.auto_categories.push(target_id);
        }
        if undo.was_default && self.data.prefs.default_category.is_none() {
            self.data.prefs.default_category = Some(target_id);
        }
        if undo.was_start_on && self.data.prefs.start_on.is_empty() {
            self.data.prefs.start_on = target_id.to_string();
        }
        if let Some(view) = undo.library_view {
            self.data.prefs.library_options.categories.entry(target_id).or_insert(view);
        }
        self.data.categories_changed = true;
        self.invalidate_indices();
        self.bump_library_gen();
        true
    }

    pub(super) fn drop_category(&mut self, id: i64) {
        if let Some(c) = self.data.categories.iter().find(|c| c.id == id) {
            // The server only takes deletions by uid.
            if c.uid != 0 {
                self.data.deleted_category_uids.push(c.uid);
            } else {
                self.data.deleted_categories.push(c.name.to_lowercase());
            }
        }
        self.forget_category(id, false);
        self.data.categories_changed = true;
    }

    /// `gone` means the server already dropped it.
    pub(super) fn forget_category(&mut self, id: i64, gone: bool) {
        self.data.categories.retain(|c| c.id != id);
        if gone {
            for s in &mut self.data.series {
                let has_cat = s.categories.contains(&id);
                let has_gone = [&s.sync, &s.sync1]
                    .into_iter()
                    .flatten()
                    .any(|m| m.sent.categories.contains(&id));
                if !has_cat && !has_gone {
                    continue;
                }
                let s = Arc::make_mut(s);
                s.categories.retain(|i| *i != id);
                for m in [&mut s.sync, &mut s.sync1].into_iter().flatten() {
                    if let Some(at) = m.sent.categories.iter().position(|i| *i == id) {
                        m.sent.categories.remove(at);
                        if at < m.sent.category_orders.len() {
                            m.sent.category_orders.remove(at);
                        }
                    }
                }
            }
        } else {
            let positions = self
                .ensure_indices()
                .by_category
                .get(&id)
                .cloned()
                .unwrap_or_default();
            for ix in positions {
                if let Some(s) = self.data.series.get_mut(ix) {
                    Arc::make_mut(s).categories.retain(|i| *i != id);
                }
            }
        }
        self.invalidate_indices();
        self.bump_library_gen();
        // A new category can reuse the number, so forget it here too
        self.data.prefs.nsfw_categories.retain(|i| *i != id);
        self.data.prefs.hidden_categories.retain(|i| *i != id);
        self.data.prefs.auto_delete_excluded_cats.retain(|i| *i != id);
        self.data.prefs.paused_categories.retain(|i| *i != id);
        self.data.prefs.auto_categories.retain(|i| *i != id);
        self.data.prefs.library_options.categories.remove(&id);
        if self.data.prefs.default_category == Some(id) {
            self.data.prefs.default_category = None;
        }
        if self.data.prefs.start_on == id.to_string() {
            self.data.prefs.start_on.clear();
        }
    }

    pub(crate) fn categories_changed(&self) -> bool {
        self.data.categories_changed
    }

    pub(crate) fn deleted_category_uids(&self) -> Vec<i64> {
        self.data.deleted_category_uids.clone()
    }

    /// Clears what a merge carried, and persists server-stamped `modified`/`version` so servers that drop field 603 don't loop.
    pub(crate) fn categories_sent(&mut self, sent: &[Category], deleted: &[i64]) {
        self.data.deleted_category_uids.retain(|u| !deleted.contains(u));
        for c in &mut self.data.categories {
            if let Some(s) = sent.iter().find(|s| s.id == c.id && s.name == c.name && s.order == c.order) {
                if c.modified == 0 && s.modified > 0 {
                    c.modified = s.modified;
                }
                if s.version > c.version {
                    c.version = s.version;
                }
            }
        }
        let now = &self.data.categories;
        // Later changes stay marked.
        if now.len() == sent.len() && now.iter().all(|c| sent.iter().any(|s| s.id == c.id && s.order == c.order && s.name == c.name)) {
            self.data.categories_changed = false;
        }
    }

    /// `sent` is what a merge uploaded, or none for a snapshot.
    pub(crate) fn take_categories(&mut self, server: Vec<Category>, sent: Option<&[Category]>) {
        // Forget names the server no longer has.
        self.data.deleted_categories.retain(|n| server.iter().any(|c| c.name.to_lowercase() == *n));
        let absent = self.adopt(server);
        // Only drop what the server has seen.
        let all = sent.is_none() && !self.data.categories_changed;
        for id in absent {
            if all || sent.is_some_and(|s| s.iter().any(|c| c.id == id)) {
                self.forget_category(id, true);
            }
        }
        // Renumbering isn't a change to send.
        let categories = &self.data.categories;
        for s in &mut self.data.series {
            if s.sync.is_some() {
                let s = Arc::make_mut(s);
                if let Some(m) = &mut s.sync {
                    m.sent.category_orders = m.sent.categories.iter().filter_map(|id| category_order_from_id(categories, *id)).collect();
                }
            }
        }
        self.bump_library_gen();
    }

    /// Matches by uid then name, and returns the ids the server lacks.
    fn adopt(&mut self, server: Vec<Category>) -> Vec<i64> {
        let server: Vec<Category> = server
            .into_iter()
            .filter(|c| !(c.uid != 0 && self.data.deleted_category_uids.contains(&c.uid)) && !self.data.deleted_categories.contains(&c.name.to_lowercase()))
            .collect();
        let local = &mut self.data.categories;
        let mut next_id = local.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        let mut left = vec![true; local.len()];
        let mut found: Vec<Option<usize>> = vec![None; server.len()];
        for by_uid in [true, false] {
            for (c, slot) in server.iter().zip(&mut found) {
                if slot.is_none() {
                    *slot = (0..left.len()).find(|&i| left[i] && if by_uid { c.uid != 0 && local[i].uid == c.uid } else { local[i].name.eq_ignore_ascii_case(&c.name) });
                    if let Some(i) = *slot {
                        left[i] = false;
                    }
                }
            }
        }
        for (mut c, slot) in server.into_iter().zip(found) {
            if let Some(i) = slot {
                c.id = local[i].id;
                if c.modified == 0 && local[i].modified > 0 {
                    c.modified = local[i].modified;
                    c.version = c.version.max(local[i].version);
                }
                local[i] = c;
            } else {
                c.id = next_id;
                next_id += 1;
                local.push(c);
            }
        }
        // On a clash the local one moves.
        let mut free = local.iter().map(|c| c.order).max().unwrap_or(0) + 1;
        let mut seen = std::collections::HashSet::new();
        let mut by_rank: Vec<usize> = (0..local.len()).collect();
        by_rank.sort_by_key(|&i| (left.get(i) == Some(&true), local[i].order));
        for i in by_rank {
            if !seen.insert(local[i].order) {
                local[i].order = free;
                free += 1;
                self.data.categories_changed = true;
            }
        }
        (0..left.len()).filter(|&i| left[i]).map(|i| local[i].id).collect()
    }

    /// Categories from a backup file, sent on the next sync.
    pub(crate) fn restore_categories(&mut self, categories: Vec<Category>) {
        if !categories.is_empty() {
            // An old stamp would have the phone drop them again.
            self.adopt(categories.into_iter().map(|c| Category { modified: 0, ..c }).collect());
            self.data.categories_changed = true;
            self.bump_library_gen();
        }
    }

    pub fn reorder_category(
        &mut self,
        from_id: i64,
        to_id: i64,
        cx: &mut Context<Self>,
    ) {
        self.data.categories.sort_by_key(|c| c.order);

        let Some(from) = self.data.categories.iter().position(|c| c.id == from_id) else {
            return;
        };
        let Some(to) = self.data.categories.iter().position(|c| c.id == to_id) else {
            return;
        };

        if from == to {
            return;
        }

        let category = self.data.categories.remove(from);
        self.data.categories.insert(to, category);

        // The vector is now the desired order. Update the Mihon order values.
        for (i, category) in self.data.categories.iter_mut().enumerate() {
            category.order = i as i64;
        }

        self.data.categories_changed = true;
        self.bump_library_gen();
        self.save_meta(cx);
        cx.notify();
    }
}
