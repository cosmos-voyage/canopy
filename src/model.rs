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
        if crate::shortcut::is_apps_folder_path(path) {
            return Self::AppShortcut;
        }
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
    pub show_branch_labels: bool,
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
            show_branch_labels: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddItemResult {
    Added(u64),
    Duplicate {
        existing_id: u64,
        existing_name: String,
        branch_label: String,
    },
    InvalidTarget,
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
    if let Some(aumid) = crate::shortcut::extract_aumid(path) {
        return format!("shell:appsfolder\\{}", aumid.to_lowercase());
    }
    let mut normalized = path.trim().replace('/', "\\");
    while normalized.ends_with('\\') {
        let bytes = normalized.as_bytes();
        if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'\\' {
            break;
        }
        normalized.pop();
    }
    normalized.to_ascii_lowercase()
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

    #[allow(dead_code)]
    pub fn load_from(path: &Path) -> (Self, bool) {
        let (data, is_new, _) = Self::load_from_with_info(path);
        (data, is_new)
    }

    pub fn load_from_with_info(path: &Path) -> (Self, bool, usize) {
        if path.exists() {
            match std::fs::read_to_string(path) {
                Ok(raw) => match serde_json::from_str::<AppData>(&raw) {
                    Ok(mut data) => {
                        data.ensure_next_id_consistent();
                        data.migrate_legacy_sprout_inbox();
                        let deduped = data.deduplicate_existing_items();
                        data.refresh_missing_flags();
                        return (data, false, deduped);
                    }
                    Err(_) => {
                        backup_corrupt_config(path);
                    }
                },
                Err(_) => {
                    backup_corrupt_config(path);
                }
            }
        }
        (Self::default(), true, 0)
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(std::io::Error::other)?;
        let tmp_path = path.with_extension("json.tmp");
        {
            let mut file = std::fs::File::create(&tmp_path)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()?;
        }
        if let Err(err) = replace_config_file(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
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

    pub fn find_item_by_identity(&self, identity_key: &str) -> Option<(u64, String, String)> {
        if identity_key.is_empty() {
            return None;
        }
        for b in &self.branches {
            for it in &b.items {
                if crate::shortcut::item_identity_key(&it.path) == identity_key {
                    return Some((it.id, it.name.clone(), b.name.clone()));
                }
            }
            for sb in &b.sub_branches {
                for it in &sb.items {
                    if crate::shortcut::item_identity_key(&it.path) == identity_key {
                        return Some((
                            it.id,
                            it.name.clone(),
                            format!("{} / {}", b.name, sb.name),
                        ));
                    }
                }
            }
        }
        None
    }

    pub fn deduplicate_existing_items(&mut self) -> usize {
        let mut seen = HashSet::new();
        let mut removed = 0usize;

        let retain_unique = |items: &mut Vec<LeafItem>, seen: &mut HashSet<String>, removed: &mut usize| {
            items.retain(|it| {
                let key = crate::shortcut::item_identity_key(&it.path);
                if key.is_empty() || seen.insert(key) {
                    true
                } else {
                    *removed += 1;
                    false
                }
            });
        };

        // Pass 1: Keep items in user custom branches first
        for b in &mut self.branches {
            if b.is_imported_branch() {
                continue;
            }
            retain_unique(&mut b.items, &mut seen, &mut removed);
            for sb in &mut b.sub_branches {
                retain_unique(&mut sb.items, &mut seen, &mut removed);
            }
        }

        // Pass 2: Deduplicate imported branches (Desktop before StartMenu, then others)
        for src in [Some(InboxSource::Desktop), Some(InboxSource::StartMenu), None] {
            for b in &mut self.branches {
                if !b.is_imported_branch() {
                    continue;
                }
                if src.is_some() && b.inbox_source != src {
                    continue;
                }
                if src.is_none()
                    && matches!(
                        b.inbox_source,
                        Some(InboxSource::Desktop) | Some(InboxSource::StartMenu)
                    )
                {
                    continue;
                }
                retain_unique(&mut b.items, &mut seen, &mut removed);
                for sb in &mut b.sub_branches {
                    retain_unique(&mut sb.items, &mut seen, &mut removed);
                }
            }
        }

        removed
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
    /// Removes from `ignored_paths` if present and blocks duplicates across the whole tree
    /// using target + arguments identity matching.
    pub fn add_item_to_target_checked(&mut self, path: &str, target: DropTargetNode) -> AddItemResult {
        let trimmed = path.trim();
        if trimmed.is_empty() || !self.target_exists(target) {
            return AddItemResult::InvalidTarget;
        }
        let key = crate::shortcut::item_identity_key(trimmed);
        if let Some((existing_id, existing_name, branch_label)) = self.find_item_by_identity(&key) {
            return AddItemResult::Duplicate {
                existing_id,
                existing_name,
                branch_label,
            };
        }
        let norm = normalize_path(trimmed);
        self.ignored_paths.retain(|p| {
            normalize_path(p) != norm && crate::shortcut::item_identity_key(p) != key
        });

        let id = self.alloc_id();
        let mut item = LeafItem {
            id,
            name: default_display_name(trimmed),
            path: trimmed.to_string(),
            kind: ItemKind::from_path(trimmed),
            missing: !crate::shortcut::item_path_exists(trimmed),
        };
        if item.name.trim().is_empty() {
            item.name = default_display_name(trimmed);
        }
        if self.push_item_to_target(item, target) {
            AddItemResult::Added(id)
        } else {
            AddItemResult::InvalidTarget
        }
    }

    pub fn add_item_to_target(&mut self, path: &str, target: DropTargetNode) -> Option<u64> {
        match self.add_item_to_target_checked(path, target) {
            AddItemResult::Added(id) => Some(id),
            _ => None,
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

    pub fn refresh_missing_flags_with_apps(
        &mut self,
        active_aumids: Option<&HashSet<String>>,
    ) -> usize {
        let mut missing_count = 0usize;
        let mut check_item = |item: &mut LeafItem| {
            if let Some(aumid) = crate::shortcut::extract_aumid(&item.path) {
                if let Some(set) = active_aumids {
                    item.missing = !set.contains(&aumid.to_lowercase());
                }
            } else {
                item.missing = !Path::new(&item.path).exists();
            }
            if item.missing {
                missing_count += 1;
            }
        };

        for b in &mut self.branches {
            for item in &mut b.items {
                check_item(item);
            }
            for sb in &mut b.sub_branches {
                for item in &mut sb.items {
                    check_item(item);
                }
            }
        }
        missing_count
    }

    pub fn refresh_local_missing_flags(&mut self) -> usize {
        self.refresh_missing_flags_with_apps(None)
    }

    pub fn refresh_missing_flags(&mut self) -> usize {
        let has_apps_folder = self.branches.iter().any(|b| {
            b.items
                .iter()
                .any(|i| crate::shortcut::is_apps_folder_path(&i.path))
                || b.sub_branches.iter().any(|sb| {
                    sb.items
                        .iter()
                        .any(|i| crate::shortcut::is_apps_folder_path(&i.path))
                })
        });
        let active_aumids = if has_apps_folder {
            Some(crate::shortcut::active_apps_folder_aumids())
        } else {
            None
        };
        self.refresh_missing_flags_with_apps(active_aumids.as_ref())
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

        // Adding same path to another branch is blocked and leaves original item in place
        let life_id = data.add_branch("生活");
        let res = data.add_item_to_target_checked(
            r"c:\users\public\desktop\example.lnk\",
            DropTargetNode::MainBranch(life_id),
        );
        assert!(matches!(
            res,
            AddItemResult::Duplicate { existing_id, .. } if existing_id == id2
        ));
        let work = data.branches.iter().find(|b| b.id == work_id).unwrap();
        let life = data.branches.iter().find(|b| b.id == life_id).unwrap();
        assert_eq!(work.items.len(), 1);
        assert_eq!(life.items.len(), 0);
    }

    fn create_test_lnk(lnk_path: &Path, target: &str, args: &str) {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

        let _com = crate::shortcut::ComGuard::init();
        let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let t_w = to_w(target);
            link.SetPath(PCWSTR(t_w.as_ptr())).unwrap();
            if !args.is_empty() {
                let a_w = to_w(args);
                link.SetArguments(PCWSTR(a_w.as_ptr())).unwrap();
            }
            let pf: IPersistFile = link.cast().unwrap();
            let p_w = to_w(&lnk_path.to_string_lossy());
            pf.Save(PCWSTR(p_w.as_ptr()), true).unwrap();
        }
    }

    #[test]
    fn smart_shortcut_dedup_by_target_and_args() {
        let dir = std::env::temp_dir().join(format!("canopy_lnk_dedup_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let lnk_a = dir.join("NotepadA.lnk");
        let lnk_b = dir.join("NotepadB.lnk");
        let lnk_diff_args = dir.join("NotepadHosts.lnk");
        let url_a = dir.join("DocsA.url");
        let url_b = dir.join("DocsB.url");

        create_test_lnk(&lnk_a, r"C:\Windows\System32\notepad.exe", "");
        create_test_lnk(&lnk_b, r"C:\Windows\System32\notepad.exe", "");
        create_test_lnk(&lnk_diff_args, r"C:\Windows\System32\notepad.exe", r"C:\Windows\System32\drivers\etc\hosts");
        std::fs::write(&url_a, "[InternetShortcut]\r\nURL=https://example.com/\r\n").unwrap();
        std::fs::write(&url_b, "[InternetShortcut]\r\nURL=https://EXAMPLE.COM\r\n").unwrap();

        let mut data = AppData::default();
        let work_id = data.add_branch("工作");
        let life_id = data.add_branch("生活");

        // 1. Add lnk_a -> succeeds
        assert!(matches!(
            data.add_item_to_target_checked(&lnk_a.to_string_lossy(), DropTargetNode::MainBranch(work_id)),
            AddItemResult::Added(_)
        ));
        // 2. Add lnk_b (different .lnk path, same target + empty args) -> Duplicate
        assert!(matches!(
            data.add_item_to_target_checked(&lnk_b.to_string_lossy(), DropTargetNode::MainBranch(life_id)),
            AddItemResult::Duplicate { .. }
        ));
        // 3. Add raw notepad.exe -> Duplicate with lnk_a
        assert!(matches!(
            data.add_item_to_target_checked(r"C:\Windows\System32\notepad.exe", DropTargetNode::MainBranch(life_id)),
            AddItemResult::Duplicate { .. }
        ));
        // 4. Add lnk_diff_args (same target, different args) -> Allowed
        assert!(matches!(
            data.add_item_to_target_checked(&lnk_diff_args.to_string_lossy(), DropTargetNode::MainBranch(work_id)),
            AddItemResult::Added(_)
        ));
        // 5. Add url_a then url_b -> url_b blocked as Duplicate
        assert!(matches!(
            data.add_item_to_target_checked(&url_a.to_string_lossy(), DropTargetNode::MainBranch(work_id)),
            AddItemResult::Added(_)
        ));
        assert!(matches!(
            data.add_item_to_target_checked(&url_b.to_string_lossy(), DropTargetNode::MainBranch(life_id)),
            AddItemResult::Duplicate { .. }
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deduplicate_existing_items_prefers_user_custom_branch() {
        let mut data = AppData::default();
        let desk_id = data.ensure_inbox_branch(InboxSource::Desktop);
        let work_id = data.add_branch("工作");

        let id1 = data.alloc_id();
        data.branches.iter_mut().find(|b| b.id == desk_id).unwrap().items.push(LeafItem {
            id: id1,
            name: "Notepad".into(),
            path: r"C:\Windows\System32\notepad.exe".into(),
            kind: ItemKind::AppShortcut,
            missing: false,
        });
        let id2 = data.alloc_id();
        data.branches.iter_mut().find(|b| b.id == work_id).unwrap().items.push(LeafItem {
            id: id2,
            name: "记事本".into(),
            path: r"c:\windows\system32\notepad.exe\".into(),
            kind: ItemKind::AppShortcut,
            missing: false,
        });

        let removed = data.deduplicate_existing_items();
        assert_eq!(removed, 1);
        assert_eq!(data.branches.iter().find(|b| b.id == desk_id).unwrap().items.len(), 0);
        let work = data.branches.iter().find(|b| b.id == work_id).unwrap();
        assert_eq!(work.items.len(), 1);
        assert_eq!(work.items[0].name, "记事本");
    }

    #[test]
    fn show_branch_labels_defaults_true_and_round_trips() {
        let mut data = AppData::default();
        assert!(data.settings.show_branch_labels);
        data.settings.show_branch_labels = false;
        let json = serde_json::to_string(&data).unwrap();
        let parsed: AppData = serde_json::from_str(&json).unwrap();
        assert!(!parsed.settings.show_branch_labels);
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

    #[test]
    fn local_missing_refresh_preserves_apps_folder_and_explicit_set_updates_it() {
        let mut data = AppData::default();
        let sm_id = data.ensure_inbox_branch(InboxSource::StartMenu);
        let store_id = data.alloc_id();
        let local_id = data.alloc_id();
        let sm = data.branches.iter_mut().find(|b| b.id == sm_id).unwrap();
        sm.items.push(LeafItem {
            id: store_id,
            name: "StoreApp".into(),
            path: "shell:AppsFolder\\Vendor.StoreApp_12345!App".into(),
            kind: ItemKind::AppShortcut,
            missing: false,
        });
        sm.items.push(LeafItem {
            id: local_id,
            name: "MissingExe".into(),
            path: r"C:\NonExistent\CanopyLocalMissingTest.exe".into(),
            kind: ItemKind::AppShortcut,
            missing: false,
        });

        // Local refresh checks filesystem items without resetting AppsFolder missing state
        assert_eq!(data.refresh_local_missing_flags(), 1);
        assert!(!data.find_item(store_id).unwrap().missing);
        assert!(data.find_item(local_id).unwrap().missing);

        // Mark StoreApp as missing via explicit active AUMID set, then verify local refresh keeps it
        let empty_apps = HashSet::new();
        assert_eq!(data.refresh_missing_flags_with_apps(Some(&empty_apps)), 2);
        assert!(data.find_item(store_id).unwrap().missing);
        assert_eq!(data.refresh_local_missing_flags(), 2);
        assert!(data.find_item(store_id).unwrap().missing);

        // Re-appearing in active set clears StoreApp missing flag
        let mut active = HashSet::new();
        active.insert("vendor.storeapp_12345!app".to_string());
        assert_eq!(data.refresh_missing_flags_with_apps(Some(&active)), 1);
        assert!(!data.find_item(store_id).unwrap().missing);
    }

    #[test]
    fn save_to_writes_atomically_without_leaving_tmp() {
        let dir = std::env::temp_dir().join(format!(
            "canopy_atomic_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cfg = dir.join("canopy.json");
        let tmp = cfg.with_extension("json.tmp");
        let mut data = AppData::default();
        data.add_branch("Work");
        data.save_to(&cfg).expect("initial save");
        assert!(cfg.exists());
        assert!(!tmp.exists());

        data.add_branch("Personal");
        data.save_to(&cfg).expect("overwrite save");
        assert!(!tmp.exists());
        let (reloaded, is_new, _) = AppData::load_from_with_info(&cfg);
        assert!(!is_new);
        assert!(reloaded.branches.iter().any(|b| b.name == "Personal"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_from_backs_up_corrupt_config() {
        let dir = std::env::temp_dir().join(format!(
            "canopy_corrupt_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("canopy.json");
        std::fs::write(&cfg, "{broken json").unwrap();

        let (_, is_new, _) = AppData::load_from_with_info(&cfg);
        assert!(is_new);
        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name.starts_with("canopy.json.corrupt.") && name.ends_with(".bak")
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(
            std::fs::read_to_string(backups[0].path()).unwrap(),
            "{broken json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn backup_corrupt_config(path: &Path) {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "canopy.json".to_string());
    let backup_path = path.with_file_name(format!("{file_name}.corrupt.{ts}.bak"));
    if std::fs::rename(path, &backup_path).is_err() {
        let _ = std::fs::copy(path, &backup_path);
    }
}

#[cfg(windows)]
fn replace_config_file(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

    let src_w: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe { MoveFileExW(PCWSTR(src_w.as_ptr()), PCWSTR(dst_w.as_ptr()), MOVEFILE_REPLACE_EXISTING) }
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))
}

#[cfg(not(windows))]
fn replace_config_file(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::rename(tmp, dst)
}
