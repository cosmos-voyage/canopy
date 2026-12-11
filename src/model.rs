use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    NightSakura,
    EmeraldForest,
    AutumnMaple,
    AuroraBlue,
}

impl Default for ThemeId {
    fn default() -> Self {
        Self::NightSakura
    }
}

impl ThemeId {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::NightSakura => "夜樱微光",
            Self::EmeraldForest => "青翠森林",
            Self::AutumnMaple => "秋枫暖金",
            Self::AuroraBlue => "极光幻蓝",
        }
    }

    pub fn all() -> [ThemeId; 4] {
        [
            Self::NightSakura,
            Self::EmeraldForest,
            Self::AutumnMaple,
            Self::AuroraBlue,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    Hover,
    Click,
}

impl Default for TriggerMode {
    fn default() -> Self {
        Self::Hover
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    AppShortcut,
    FileOrFolder,
}

impl ItemKind {
    pub fn from_path(path: &str) -> Self {
        let p = Path::new(path);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "lnk" | "url" | "appref-ms" | "exe" | "bat" | "cmd" | "msc" | "com" => {
                Self::AppShortcut
            }
            _ => Self::FileOrFolder,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxSource {
    Desktop,
    StartMenu,
}

impl InboxSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "桌面",
            Self::StartMenu => "开始菜单",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LeafItem {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub kind: ItemKind,
    #[serde(skip)]
    pub missing: bool,
}

impl Default for LeafItem {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            path: String::new(),
            kind: ItemKind::FileOrFolder,
            missing: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SubBranch {
    pub id: u64,
    pub name: String,
    pub inbox_source: Option<InboxSource>,
    pub items: Vec<LeafItem>,
}

impl Default for SubBranch {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            inbox_source: None,
            items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Branch {
    pub id: u64,
    pub name: String,
    pub is_sprout_inbox: bool,
    pub inbox_source: Option<InboxSource>,
    pub collapsed: bool,
    pub sub_branches: Vec<SubBranch>,
    pub items: Vec<LeafItem>,
}

impl Default for Branch {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            is_sprout_inbox: false,
            inbox_source: None,
            collapsed: false,
            sub_branches: Vec::new(),
            items: Vec::new(),
        }
    }
}

impl Branch {
    pub fn is_imported_branch(&self) -> bool {
        self.inbox_source.is_some() || self.is_sprout_inbox
    }

    pub fn total_items(&self) -> usize {
        self.items.len()
            + self
                .sub_branches
                .iter()
                .map(|sb| sb.items.len())
                .sum::<usize>()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeId,
    pub trigger_mode: TriggerMode,
    pub hover_delay_ms: u32,
    pub close_on_launch: bool,
    pub star_threshold: usize,
    pub seed_x: Option<f32>,
    pub seed_y: Option<f32>,
    pub hotkey_mod: u32,
    pub hotkey_vk: u32,
    pub auto_start: bool,
    pub lock_seed_pos: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeId::NightSakura,
            trigger_mode: TriggerMode::Hover,
            hover_delay_ms: 300,
            close_on_launch: true,
            star_threshold: 15,
            seed_x: None,
            seed_y: None,
            hotkey_mod: 0x0001, // MOD_ALT
            hotkey_vk: 0xC0,    // VK_OEM_3 (`~)
            auto_start: false,
            lock_seed_pos: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTargetNode {
    MainBranch(u64),
    SubBranch(u64),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppData {
    pub version: u32,
    pub next_id: u64,
    pub settings: Settings,
    pub branches: Vec<Branch>,
    pub ignored_paths: Vec<String>,
}

impl Default for AppData {
    fn default() -> Self {
        let mut data = Self {
            version: 1,
            next_id: 1,
            settings: Settings::default(),
            branches: Vec::new(),
            ignored_paths: Vec::new(),
        };
        data.ensure_inbox_branch(InboxSource::Desktop);
        data.ensure_inbox_branch(InboxSource::StartMenu);
        data
    }
}

pub fn normalize_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['\\', '/']);
    trimmed.to_ascii_lowercase()
}

pub fn default_display_name(path: &str) -> String {
    let p = Path::new(path);
    let kind = ItemKind::from_path(path);
    if p.is_dir() || kind == ItemKind::FileOrFolder {
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if !name.is_empty() {
                // For regular files like report.pdf, show file_name or stem?
                // Keep extension for files if helpful, or stem for shortcuts.
                return if kind == ItemKind::AppShortcut {
                    p.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(name)
                        .to_string()
                } else {
                    name.to_string()
                };
            }
        }
    }
    p.file_stem()
        .or_else(|| p.file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.to_string())
}

pub fn resolve_config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let portable_marker = dir.join("portable");
            let portable_cfg = dir.join("canopy.json");
            if portable_marker.exists() || portable_cfg.exists() {
                return portable_cfg;
            }
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("Canopy").join("canopy.json");
    }
    PathBuf::from("canopy.json")
}

impl AppData {
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn load_from(path: &Path) -> (Self, bool) {
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(mut data) = serde_json::from_str::<AppData>(&raw) {
                data.ensure_next_id_consistent();
                data.migrate_legacy_sprout_inbox();
                data.refresh_missing_flags();
                return (data, false);
            }
        }
        (Self::default(), true)
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        std::fs::write(path, json)
    }

    fn ensure_next_id_consistent(&mut self) {
        let mut max_id = 0u64;
        for b in &self.branches {
            max_id = max_id.max(b.id);
            for item in &b.items {
                max_id = max_id.max(item.id);
            }
            for sb in &b.sub_branches {
                max_id = max_id.max(sb.id);
                for item in &sb.items {
                    max_id = max_id.max(item.id);
                }
            }
        }
        if self.next_id <= max_id {
            self.next_id = max_id + 1;
        }
    }

    pub fn ensure_inbox_branch(&mut self, source: InboxSource) -> u64 {
        if let Some(b) = self.branches.iter().find(|b| b.inbox_source == Some(source)) {
            return b.id;
        }
        let id = self.alloc_id();
        self.branches.push(Branch {
            id,
            name: source.label().to_string(),
            is_sprout_inbox: false,
            inbox_source: Some(source),
            collapsed: false,
            sub_branches: Vec::new(),
            items: Vec::new(),
        });
        id
    }

    pub fn migrate_legacy_sprout_inbox(&mut self) {
        let mut legacy = Vec::new();
        let mut kept = Vec::with_capacity(self.branches.len());
        for b in std::mem::take(&mut self.branches) {
            if b.is_sprout_inbox && b.inbox_source.is_none() {
                legacy.push(b);
            } else {
                kept.push(b);
            }
        }
        self.branches = kept;

        if !legacy.is_empty() {
            let desk_id = self.ensure_inbox_branch(InboxSource::Desktop);
            let sm_id = self.ensure_inbox_branch(InboxSource::StartMenu);
            for old in legacy {
                for sb in old.sub_branches {
                    match sb.inbox_source {
                        Some(InboxSource::StartMenu) => {
                            if let Some(b) = self.branches.iter_mut().find(|b| b.id == sm_id) {
                                b.items.extend(sb.items);
                            }
                        }
                        Some(InboxSource::Desktop) => {
                            if let Some(b) = self.branches.iter_mut().find(|b| b.id == desk_id) {
                                b.items.extend(sb.items);
                            }
                        }
                        None => {
                            if let Some(b) = self.branches.iter_mut().find(|b| b.id == desk_id) {
                                b.sub_branches.push(sb);
                            }
                        }
                    }
                }
                if !old.items.is_empty() {
                    if let Some(b) = self.branches.iter_mut().find(|b| b.id == desk_id) {
                        b.items.extend(old.items);
                    }
                }
            }
        }

        if self.branches.is_empty() {
            self.ensure_inbox_branch(InboxSource::Desktop);
            self.ensure_inbox_branch(InboxSource::StartMenu);
        }
    }

    pub fn add_branch(&mut self, name: impl Into<String>) -> u64 {
        let name = name.into().trim().to_string();
        let name = if name.is_empty() {
            "新分类".to_string()
        } else {
            name
        };
        let id = self.alloc_id();
        let branch = Branch {
            id,
            name,
            is_sprout_inbox: false,
            inbox_source: None,
            collapsed: false,
            sub_branches: Vec::new(),
            items: Vec::new(),
        };
        self.branches.push(branch);
        id
    }

    pub fn rename_branch(&mut self, id: u64, new_name: impl Into<String>) -> bool {
        let trimmed = new_name.into().trim().to_string();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(b) = self.branches.iter_mut().find(|b| b.id == id) {
            b.name = trimmed;
            return true;
        }
        false
    }

    pub fn delete_branch(&mut self, id: u64) -> bool {
        if let Some(pos) = self.branches.iter().position(|b| b.id == id) {
            self.branches.remove(pos);
            return true;
        }
        false
    }

    pub fn add_sub_branch(&mut self, branch_id: u64, name: impl Into<String>) -> Option<u64> {
        let trimmed = name.into().trim().to_string();
        let name = if trimmed.is_empty() {
            "小枝".to_string()
        } else {
            trimmed
        };
        if !self.branches.iter().any(|b| b.id == branch_id) {
            return None;
        }
        let sub_id = self.alloc_id();
        if let Some(b) = self.branches.iter_mut().find(|b| b.id == branch_id) {
            b.sub_branches.push(SubBranch {
                id: sub_id,
                name,
                inbox_source: None,
                items: Vec::new(),
            });
            return Some(sub_id);
        }
        None
    }

    pub fn rename_sub_branch(&mut self, sub_id: u64, new_name: impl Into<String>) -> bool {
        let trimmed = new_name.into().trim().to_string();
        if trimmed.is_empty() {
            return false;
        }
        for b in &mut self.branches {
            if let Some(sb) = b.sub_branches.iter_mut().find(|sb| sb.id == sub_id) {
                sb.name = trimmed;
                return true;
            }
        }
        false
    }

    pub fn delete_sub_branch(&mut self, sub_id: u64) -> bool {
        for b in &mut self.branches {
            if let Some(pos) = b.sub_branches.iter().position(|sb| sb.id == sub_id) {
                b.sub_branches.remove(pos);
                return true;
            }
        }
        false
    }

    pub fn toggle_branch_collapsed(&mut self, branch_id: u64) -> Option<bool> {
        if let Some(b) = self.branches.iter_mut().find(|b| b.id == branch_id) {
            b.collapsed = !b.collapsed;
            return Some(b.collapsed);
        }
        None
    }

    pub fn reorder_branch(&mut self, branch_id: u64, delta: isize) -> bool {
        let Some(pos) = self.branches.iter().position(|b| b.id == branch_id) else {
            return false;
        };
        let target = pos as isize + delta;
        if target < 0 || target >= self.branches.len() as isize {
            return false;
        }
        self.branches.swap(pos, target as usize);
        true
    }

    pub fn reorder_sub_branch(&mut self, sub_id: u64, delta: isize) -> bool {
        for b in &mut self.branches {
            if let Some(pos) = b.sub_branches.iter().position(|sb| sb.id == sub_id) {
                let target = pos as isize + delta;
                if target < 0 || target >= b.sub_branches.len() as isize {
                    return false;
                }
                b.sub_branches.swap(pos, target as usize);
                return true;
            }
        }
        false
    }

    pub fn move_sub_branch_to_branch(&mut self, sub_id: u64, target_branch_id: u64) -> bool {
        if !self.branches.iter().any(|b| b.id == target_branch_id) {
            return false;
        }
        let mut taken: Option<SubBranch> = None;
        for b in &mut self.branches {
            if b.id == target_branch_id {
                continue;
            }
            if let Some(pos) = b.sub_branches.iter().position(|sb| sb.id == sub_id) {
                taken = Some(b.sub_branches.remove(pos));
                break;
            }
        }
        if let Some(sb) = taken {
            if let Some(dst) = self.branches.iter_mut().find(|b| b.id == target_branch_id) {
                dst.sub_branches.push(sb);
                return true;
            }
        }
        false
    }

    pub fn user_main_branches(&self) -> Vec<(u64, String)> {
        self.branches
            .iter()
            .map(|b| (b.id, b.name.clone()))
            .collect()
    }

    pub fn default_user_branch_id(&mut self) -> u64 {
        if let Some(b) = self.branches.first() {
            return b.id;
        }
        self.ensure_inbox_branch(InboxSource::Desktop)
    }

    pub fn find_item(&self, item_id: u64) -> Option<&LeafItem> {
        for b in &self.branches {
            if let Some(it) = b.items.iter().find(|i| i.id == item_id) {
                return Some(it);
            }
            for sb in &b.sub_branches {
                if let Some(it) = sb.items.iter().find(|i| i.id == item_id) {
                    return Some(it);
                }
            }
        }
        None
    }

    fn take_item_by_id(&mut self, item_id: u64) -> Option<(LeafItem, bool)> {
        for b in &mut self.branches {
            let from_inbox = b.is_imported_branch();
            if let Some(pos) = b.items.iter().position(|i| i.id == item_id) {
                return Some((b.items.remove(pos), from_inbox));
            }
            for sb in &mut b.sub_branches {
                if let Some(pos) = sb.items.iter().position(|i| i.id == item_id) {
                    return Some((sb.items.remove(pos), from_inbox));
                }
            }
        }
        None
    }

    fn take_item_by_norm_path(&mut self, norm: &str) -> Option<LeafItem> {
        for b in &mut self.branches {
            if let Some(pos) = b.items.iter().position(|i| normalize_path(&i.path) == norm) {
                return Some(b.items.remove(pos));
            }
            for sb in &mut b.sub_branches {
                if let Some(pos) = sb.items.iter().position(|i| normalize_path(&i.path) == norm) {
                    return Some(sb.items.remove(pos));
                }
            }
        }
        None
    }

    fn target_exists(&self, target: DropTargetNode) -> bool {
        match target {
            DropTargetNode::MainBranch(id) => self.branches.iter().any(|b| b.id == id),
            DropTargetNode::SubBranch(id) => self
                .branches
                .iter()
                .any(|b| b.sub_branches.iter().any(|sb| sb.id == id)),
        }
    }

    fn push_item_to_target(&mut self, item: LeafItem, target: DropTargetNode) -> bool {
        match target {
            DropTargetNode::MainBranch(id) => {
                if let Some(b) = self.branches.iter_mut().find(|b| b.id == id) {
                    b.items.push(item);
                    return true;
                }
            }
            DropTargetNode::SubBranch(id) => {
                for b in &mut self.branches {
                    if let Some(sb) = b.sub_branches.iter_mut().find(|sb| sb.id == id) {
                        sb.items.push(item);
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Adds a file/folder/shortcut path to the target branch or sub-branch.
    /// Removes from `ignored_paths` if present and deduplicates across the whole tree
    /// by moving an existing item with the same normalized path instead of duplicating.
    pub fn add_item_to_target(&mut self, path: &str, target: DropTargetNode) -> Option<u64> {
        let trimmed = path.trim();
        if trimmed.is_empty() || !self.target_exists(target) {
            return None;
        }
        let norm = normalize_path(trimmed);
        self.ignored_paths.retain(|p| normalize_path(p) != norm);

        let mut item = if let Some(mut existing) = self.take_item_by_norm_path(&norm) {
            existing.path = trimmed.to_string();
            existing.kind = ItemKind::from_path(trimmed);
            existing.missing = !Path::new(trimmed).exists();
            existing
        } else {
            let id = self.alloc_id();
            LeafItem {
                id,
                name: default_display_name(trimmed),
                path: trimmed.to_string(),
                kind: ItemKind::from_path(trimmed),
                missing: !Path::new(trimmed).exists(),
            }
        };
        let id = item.id;
        if item.name.trim().is_empty() {
            item.name = default_display_name(trimmed);
        }
        if self.push_item_to_target(item, target) {
            Some(id)
        } else {
            None
        }
    }

    pub fn move_item(&mut self, item_id: u64, target: DropTargetNode) -> bool {
        if !self.target_exists(target) {
            return false;
        }
        if let Some((item, _)) = self.take_item_by_id(item_id) {
            return self.push_item_to_target(item, target);
        }
        false
    }

    pub fn rename_item(&mut self, item_id: u64, new_name: impl Into<String>) -> bool {
        let trimmed = new_name.into().trim().to_string();
        if trimmed.is_empty() {
            return false;
        }
        for b in &mut self.branches {
            if let Some(it) = b.items.iter_mut().find(|i| i.id == item_id) {
                it.name = trimmed;
                return true;
            }
            for sb in &mut b.sub_branches {
                if let Some(it) = sb.items.iter_mut().find(|i| i.id == item_id) {
                    it.name = trimmed;
                    return true;
                }
            }
        }
        false
    }

    pub fn remove_item(&mut self, item_id: u64) -> bool {
        if let Some((item, from_inbox)) = self.take_item_by_id(item_id) {
            if from_inbox {
                let norm = normalize_path(&item.path);
                if !self.ignored_paths.iter().any(|p| normalize_path(p) == norm) {
                    self.ignored_paths.push(norm);
                }
            }
            return true;
        }
        false
    }

    pub fn clear_ignored(&mut self) -> usize {
        let n = self.ignored_paths.len();
        self.ignored_paths.clear();
        n
    }

    pub fn refresh_missing_flags(&mut self) -> usize {
        let mut missing_count = 0usize;
        for b in &mut self.branches {
            for item in &mut b.items {
                item.missing = !Path::new(&item.path).exists();
                if item.missing {
                    missing_count += 1;
                }
            }
            for sb in &mut b.sub_branches {
                for item in &mut sb.items {
                    item.missing = !Path::new(&item.path).exists();
                    if item.missing {
                        missing_count += 1;
                    }
                }
            }
        }
        missing_count
    }

    pub fn withered_count(&self) -> usize {
        let mut count = 0usize;
        for b in &self.branches {
            count += b.items.iter().filter(|i| i.missing).count();
            for sb in &b.sub_branches {
                count += sb.items.iter().filter(|i| i.missing).count();
            }
        }
        count
    }

    pub fn prune_withered(&mut self) -> usize {
        let mut pruned = 0usize;
        let mut to_ignore = Vec::new();
        for b in &mut self.branches {
            let from_inbox = b.is_imported_branch();
            b.items.retain(|it| {
                if it.missing {
                    pruned += 1;
                    if from_inbox {
                        to_ignore.push(normalize_path(&it.path));
                    }
                    false
                } else {
                    true
                }
            });
            for sb in &mut b.sub_branches {
                sb.items.retain(|it| {
                    if it.missing {
                        pruned += 1;
                        if from_inbox {
                            to_ignore.push(normalize_path(&it.path));
                        }
                        false
                    } else {
                        true
                    }
                });
            }
        }
        for norm in to_ignore {
            if !self.ignored_paths.iter().any(|p| normalize_path(p) == norm) {
                self.ignored_paths.push(norm);
            }
        }
        pruned
    }

    pub fn all_normalized_paths(&self) -> HashSet<String> {
        let mut set = HashSet::new();
        for b in &self.branches {
            for item in &b.items {
                set.insert(normalize_path(&item.path));
            }
            for sb in &b.sub_branches {
                for item in &sb.items {
                    set.insert(normalize_path(&item.path));
                }
            }
        }
        set
    }

    pub fn user_drop_targets(&self) -> Vec<(DropTargetNode, String)> {
        let mut out = Vec::new();
        for b in &self.branches {
            out.push((DropTargetNode::MainBranch(b.id), b.name.clone()));
            for sb in &b.sub_branches {
                out.push((
                    DropTargetNode::SubBranch(sb.id),
                    format!("{} / {}", b.name, sb.name),
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_preserves_structure() {
        let mut data = AppData::default();
        let work_id = data.add_branch("工作");
        let sub_id = data.add_sub_branch(work_id, "开发").unwrap();
        data.add_item_to_target(
            r"C:\Windows\System32\notepad.exe",
            DropTargetNode::SubBranch(sub_id),
        );
        let json = serde_json::to_string(&data).unwrap();
        let parsed: AppData = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.branches.len(), data.branches.len());
        let work = parsed.branches.iter().find(|b| b.name == "工作").unwrap();
        assert_eq!(work.sub_branches.len(), 1);
        assert_eq!(work.sub_branches[0].items.len(), 1);
        assert_eq!(work.sub_branches[0].items[0].kind, ItemKind::AppShortcut);
    }

    #[test]
    fn deduplicate_and_unignore_on_manual_add() {
        let mut data = AppData::default();
        let work_id = data.add_branch("工作");
        let desk_id = data.ensure_inbox_branch(InboxSource::Desktop);
        let p = r"C:\Users\Public\Desktop\Example.lnk";
        let id1 = data
            .add_item_to_target(p, DropTargetNode::MainBranch(desk_id))
            .unwrap();
        assert!(data.remove_item(id1));
        assert_eq!(data.ignored_paths.len(), 1);

        // Manual add should un-ignore and add once
        let id2 = data
            .add_item_to_target(p, DropTargetNode::MainBranch(work_id))
            .unwrap();
        assert!(data.ignored_paths.is_empty());
        assert_eq!(data.all_normalized_paths().len(), 1);

        // Adding same path to another branch moves it instead of duplicating
        let life_id = data.add_branch("生活");
        let id3 = data
            .add_item_to_target(
                r"c:\users\public\desktop\example.lnk\",
                DropTargetNode::MainBranch(life_id),
            )
            .unwrap();
        assert_eq!(id2, id3);
        let work = data.branches.iter().find(|b| b.id == work_id).unwrap();
        let life = data.branches.iter().find(|b| b.id == life_id).unwrap();
        assert_eq!(work.items.len(), 0);
        assert_eq!(life.items.len(), 1);
    }

    #[test]
    fn withered_leaf_detection() {
        let mut data = AppData::default();
        let b_id = data.default_user_branch_id();
        data.add_item_to_target(
            r"C:\NonExistent\CanopyMissingTest\ghost_app.exe",
            DropTargetNode::MainBranch(b_id),
        );
        let missing = data.refresh_missing_flags();
        assert_eq!(missing, 1);
        let b = data.branches.iter().find(|b| b.id == b_id).unwrap();
        assert!(b.items[0].missing);
    }

    #[test]
    fn prune_withered_leaves() {
        let mut data = AppData::default();
        let custom_id = data.add_branch("工作");
        let desk_id = data.ensure_inbox_branch(InboxSource::Desktop);

        data.add_item_to_target(
            r"C:\Windows\notepad.exe",
            DropTargetNode::MainBranch(custom_id),
        )
        .unwrap();
        data.add_item_to_target(
            r"C:\NonExistent\DeadUserApp.exe",
            DropTargetNode::MainBranch(custom_id),
        )
        .unwrap();
        data.add_item_to_target(
            r"C:\NonExistent\DeadInboxShortcut.lnk",
            DropTargetNode::MainBranch(desk_id),
        )
        .unwrap();

        assert_eq!(data.refresh_missing_flags(), 2);
        assert_eq!(data.withered_count(), 2);

        let pruned = data.prune_withered();
        assert_eq!(pruned, 2);
        assert_eq!(data.withered_count(), 0);
        // Live item stays in custom branch; dead imported item goes to ignored_paths
        let b = data.branches.iter().find(|b| b.id == custom_id).unwrap();
        assert_eq!(b.items.len(), 1);
        assert_eq!(data.ignored_paths.len(), 1);
    }

    #[test]
    fn branch_collapse_reorder_and_sub_migration() {
        let mut data = AppData::default();
        let b1 = data.default_user_branch_id();
        let b2 = data.add_branch("工作");
        let s1 = data.add_sub_branch(b2, "开发").unwrap();
        let s2 = data.add_sub_branch(b2, "文档").unwrap();

        assert_eq!(data.toggle_branch_collapsed(b2), Some(true));
        let json = serde_json::to_string(&data).unwrap();
        let parsed: AppData = serde_json::from_str(&json).unwrap();
        assert!(parsed.branches.iter().find(|b| b.id == b2).unwrap().collapsed);

        // Reorder main branches: move b2 left twice to front (index 2 -> 1 -> 0)
        assert!(data.reorder_branch(b2, -1));
        assert!(data.reorder_branch(b2, -1));
        assert_eq!(data.user_main_branches()[0].0, b2);

        // Reorder sub-branches: move s2 left before s1
        assert!(data.reorder_sub_branch(s2, -1));
        let work = data.branches.iter().find(|b| b.id == b2).unwrap();
        assert_eq!(work.sub_branches[0].id, s2);

        // Migrate s1 from b2 to b1 ("桌面")
        assert!(data.move_sub_branch_to_branch(s1, b1));
        let desk = data.branches.iter().find(|b| b.id == b1).unwrap();
        assert_eq!(desk.sub_branches.len(), 1);
        assert_eq!(desk.sub_branches[0].id, s1);
    }

    #[test]
    fn migrates_legacy_sprout_inbox_to_default_main_branches() {
        let legacy_json = r#"{
            "version": 1,
            "next_id": 10,
            "branches": [
                {
                    "id": 1,
                    "name": "工作",
                    "is_sprout_inbox": false,
                    "sub_branches": [],
                    "items": []
                },
                {
                    "id": 2,
                    "name": "新芽",
                    "is_sprout_inbox": true,
                    "sub_branches": [
                        {
                            "id": 3,
                            "name": "桌面",
                            "inbox_source": "desktop",
                            "items": [{"id": 4, "name": "DeskApp", "path": "C:\\Windows\\notepad.exe", "kind": "app_shortcut"}]
                        },
                        {
                            "id": 5,
                            "name": "开始菜单",
                            "inbox_source": "start_menu",
                            "items": [{"id": 6, "name": "StartApp", "path": "C:\\Windows\\System32\\calc.exe", "kind": "app_shortcut"}]
                        }
                    ],
                    "items": []
                }
            ]
        }"#;
        let tmp = std::env::temp_dir().join(format!("canopy_legacy_mig_{}.json", std::process::id()));
        std::fs::write(&tmp, legacy_json).unwrap();
        let (loaded, is_new) = AppData::load_from(&tmp);
        let _ = std::fs::remove_file(&tmp);

        assert!(!is_new);
        assert!(!loaded.branches.iter().any(|b| b.name == "新芽"));
        let desk = loaded
            .branches
            .iter()
            .find(|b| b.inbox_source == Some(InboxSource::Desktop))
            .unwrap();
        let sm = loaded
            .branches
            .iter()
            .find(|b| b.inbox_source == Some(InboxSource::StartMenu))
            .unwrap();
        assert_eq!(desk.name, "桌面");
        assert_eq!(desk.items.len(), 1);
        assert_eq!(desk.items[0].name, "DeskApp");
        assert_eq!(sm.name, "开始菜单");
        assert_eq!(sm.items.len(), 1);
        assert_eq!(sm.items[0].name, "StartApp");
    }
}
