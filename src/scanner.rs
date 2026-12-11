use crate::model::{
    default_display_name, normalize_path, AppData, InboxSource, ItemKind, LeafItem,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
    KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};

#[derive(Debug, Default, Clone, Copy)]
#[allow(dead_code)]
pub struct ImportSummary {
    pub added_desktop: usize,
    pub added_start_menu: usize,
    pub missing_count: usize,
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let pwstr = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn is_shortcut_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_ascii_lowercase();
            e == "lnk" || e == "url" || e == "appref-ms"
        })
        .unwrap_or(false)
}

fn is_hidden_or_system(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    p.metadata()
        .map(|m| (m.file_attributes() & 0x2) != 0 || (m.file_attributes() & 0x4) != 0)
        .unwrap_or(false)
}

fn collect_shortcuts(dir: &Path, recursive: bool, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 4 || !dir.exists() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if is_hidden_or_system(&p) {
            continue;
        }
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
        }
        if ft.is_dir() {
            if recursive {
                collect_shortcuts(&p, true, depth + 1, out);
            }
        } else if is_shortcut_file(&p) {
            out.push(p);
        }
    }
}

fn scan_into_inbox_branch(
    data: &mut AppData,
    dirs: &[PathBuf],
    recursive: bool,
    source: InboxSource,
    seen_paths: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
) -> usize {
    let mut found = Vec::new();
    for d in dirs {
        collect_shortcuts(d, recursive, 0, &mut found);
    }
    found.sort_by(|a, b| {
        a.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
            .cmp(
                &b.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase(),
            )
    });

    let mut new_items = Vec::new();
    for p in found {
        let path_str = p.to_string_lossy().into_owned();
        let norm = normalize_path(&path_str);
        if seen_paths.contains(&norm) {
            continue;
        }
        let name = default_display_name(&path_str);
        let name_key = format!("{:?}:{}", source, name.to_lowercase());
        if seen_names.contains(&name_key) {
            // Avoid duplicate public vs user desktop/start-menu shortcuts with the exact same name
            continue;
        }
        seen_paths.insert(norm);
        seen_names.insert(name_key);
        let id = data.alloc_id();
        new_items.push(LeafItem {
            id,
            name,
            path: path_str,
            kind: ItemKind::AppShortcut,
            missing: false,
        });
    }

    let added = new_items.len();
    let branch_id = data.ensure_inbox_branch(source);
    if added > 0 {
        if let Some(branch) = data.branches.iter_mut().find(|b| b.id == branch_id) {
            branch.items.extend(new_items);
        }
    }
    added
}

pub fn import_shortcuts(data: &mut AppData) -> ImportSummary {
    let mut desktop_dirs = Vec::new();
    if let Some(d) = known_folder(&FOLDERID_Desktop) {
        desktop_dirs.push(d);
    }
    if let Some(d) = known_folder(&FOLDERID_PublicDesktop) {
        desktop_dirs.push(d);
    }

    let mut start_menu_dirs = Vec::new();
    if let Some(d) = known_folder(&FOLDERID_Programs) {
        start_menu_dirs.push(d);
    }
    if let Some(d) = known_folder(&FOLDERID_CommonPrograms) {
        start_menu_dirs.push(d);
    }

    import_shortcuts_from_dirs(data, &desktop_dirs, &start_menu_dirs)
}

pub fn import_shortcuts_from_dirs(
    data: &mut AppData,
    desktop_dirs: &[PathBuf],
    start_menu_dirs: &[PathBuf],
) -> ImportSummary {
    let mut seen_paths = data.all_normalized_paths();
    for ig in &data.ignored_paths {
        seen_paths.insert(normalize_path(ig));
    }

    let mut seen_names = HashSet::new();
    for b in &data.branches {
        if let Some(src) = b.inbox_source {
            for it in &b.items {
                seen_names.insert(format!("{:?}:{}", src, it.name.to_lowercase()));
            }
            for sb in &b.sub_branches {
                for it in &sb.items {
                    seen_names.insert(format!("{:?}:{}", src, it.name.to_lowercase()));
                }
            }
        }
    }

    let added_desktop = scan_into_inbox_branch(
        data,
        desktop_dirs,
        false,
        InboxSource::Desktop,
        &mut seen_paths,
        &mut seen_names,
    );
    let added_start_menu = scan_into_inbox_branch(
        data,
        start_menu_dirs,
        true,
        InboxSource::StartMenu,
        &mut seen_paths,
        &mut seen_names,
    );

    let missing_count = data.refresh_missing_flags();
    ImportSummary {
        added_desktop,
        added_start_menu,
        missing_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DropTargetNode;

    fn make_temp_dir(label: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("canopy_scan_test_{}_{}", label, std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn imports_only_shortcuts_and_respects_dedup_and_ignore() {
        let desk = make_temp_dir("desk");
        let sm = make_temp_dir("sm");
        let sm_sub = sm.join("Tools");
        std::fs::create_dir_all(&sm_sub).unwrap();

        let desk_lnk = desk.join("Alpha.lnk");
        let desk_txt = desk.join("Notes.txt");
        let sm_url = sm_sub.join("Docs.url");
        let sm_appref = sm.join("StoreApp.appref-ms");

        std::fs::write(&desk_lnk, b"").unwrap();
        std::fs::write(&desk_txt, b"hello").unwrap();
        std::fs::write(&sm_url, b"").unwrap();
        std::fs::write(&sm_appref, b"").unwrap();

        let mut data = AppData::default();
        // Pre-place Alpha.lnk in user branch to test deduplication
        let work = data.add_branch("工作");
        data.add_item_to_target(&desk_lnk.to_string_lossy(), DropTargetNode::MainBranch(work));

        let summary = import_shortcuts_from_dirs(&mut data, &[desk.clone()], &[sm.clone()]);
        assert_eq!(summary.added_desktop, 0); // Alpha.lnk already in 工作, Notes.txt ignored as non-shortcut
        assert_eq!(summary.added_start_menu, 2); // Docs.url and StoreApp.appref-ms

        // Remove Docs.url from StartMenu main branch -> goes into ignored_paths
        let sm_branch = data
            .branches
            .iter()
            .find(|b| b.inbox_source == Some(InboxSource::StartMenu))
            .unwrap();
        let docs_id = sm_branch
            .items
            .iter()
            .find(|i| i.name == "Docs")
            .unwrap()
            .id;
        assert!(data.remove_item(docs_id));

        // Re-scan should NOT re-import Docs.url
        let summary2 = import_shortcuts_from_dirs(&mut data, &[desk.clone()], &[sm.clone()]);
        assert_eq!(summary2.added_desktop, 0);
        assert_eq!(summary2.added_start_menu, 0);

        let _ = std::fs::remove_dir_all(&desk);
        let _ = std::fs::remove_dir_all(&sm);
    }
}
