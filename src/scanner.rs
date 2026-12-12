use crate::model::{
    default_display_name, normalize_path, AppData, InboxSource, ItemKind, LeafItem,
};
use crate::shortcut::{apps_folder_path, enumerate_apps_folder, item_identity_key, AppsFolderEntry};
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
    seen_identities: &mut HashSet<String>,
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
        let id_key = item_identity_key(&path_str);
        if !id_key.is_empty() && seen_identities.contains(&id_key) {
            continue;
        }
        let name = default_display_name(&path_str);
        let name_key = format!("{:?}:{}", source, name.to_lowercase());
        if seen_names.contains(&name_key) {
            // Avoid duplicate public vs user desktop/start-menu shortcuts with the exact same name
            continue;
        }
        seen_paths.insert(norm);
        if !id_key.is_empty() {
            seen_identities.insert(id_key);
        }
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

pub fn import_apps_folder_entries(
    data: &mut AppData,
    entries: &[AppsFolderEntry],
    seen_paths: &mut HashSet<String>,
    seen_identities: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
) -> usize {
    let mut packaged: Vec<&AppsFolderEntry> = entries.iter().filter(|e| e.is_packaged).collect();
    packaged.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    let mut new_items = Vec::new();
    for entry in packaged {
        let path = apps_folder_path(&entry.aumid);
        let norm = normalize_path(&path);
        if seen_paths.contains(&norm) {
            continue;
        }
        let aumid_key = item_identity_key(&path);
        if !aumid_key.is_empty() && seen_identities.contains(&aumid_key) {
            continue;
        }
        let target_key = entry
            .target_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(item_identity_key);
        if let Some(tk) = &target_key {
            if !tk.is_empty() && seen_identities.contains(tk) {
                continue;
            }
        }
        let name_key = format!("{:?}:{}", InboxSource::StartMenu, entry.name.to_lowercase());
        if seen_names.contains(&name_key) {
            continue;
        }

        seen_paths.insert(norm);
        if !aumid_key.is_empty() {
            seen_identities.insert(aumid_key);
        }
        if let Some(tk) = target_key {
            if !tk.is_empty() {
                seen_identities.insert(tk);
            }
        }
        seen_names.insert(name_key);
        let id = data.alloc_id();
        new_items.push(LeafItem {
            id,
            name: entry.name.clone(),
            path,
            kind: ItemKind::AppShortcut,
            missing: false,
        });
    }

    let added = new_items.len();
    let branch_id = data.ensure_inbox_branch(InboxSource::StartMenu);
    if added > 0 {
        if let Some(branch) = data.branches.iter_mut().find(|b| b.id == branch_id) {
            branch.items.extend(new_items);
        }
    }
    added
}

fn collect_seen_state(data: &AppData) -> (HashSet<String>, HashSet<String>, HashSet<String>) {
    let mut seen_paths = data.all_normalized_paths();
    let mut seen_identities = HashSet::new();
    let mut seen_names = HashSet::new();

    for b in &data.branches {
        for it in &b.items {
            let key = item_identity_key(&it.path);
            if !key.is_empty() {
                seen_identities.insert(key);
            }
        }
        for sb in &b.sub_branches {
            for it in &sb.items {
                let key = item_identity_key(&it.path);
                if !key.is_empty() {
                    seen_identities.insert(key);
                }
            }
        }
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

    for ig in &data.ignored_paths {
        seen_paths.insert(normalize_path(ig));
        let key = item_identity_key(ig);
        if !key.is_empty() {
            seen_identities.insert(key);
        }
    }

    (seen_paths, seen_identities, seen_names)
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

    let (mut seen_paths, mut seen_identities, mut seen_names) = collect_seen_state(data);
    let added_desktop = scan_into_inbox_branch(
        data,
        &desktop_dirs,
        false,
        InboxSource::Desktop,
        &mut seen_paths,
        &mut seen_identities,
        &mut seen_names,
    );
    let mut added_start_menu = scan_into_inbox_branch(
        data,
        &start_menu_dirs,
        true,
        InboxSource::StartMenu,
        &mut seen_paths,
        &mut seen_identities,
        &mut seen_names,
    );
    let apps_entries = enumerate_apps_folder();
    added_start_menu += import_apps_folder_entries(
        data,
        &apps_entries,
        &mut seen_paths,
        &mut seen_identities,
        &mut seen_names,
    );

    let active_aumids: HashSet<String> = apps_entries
        .iter()
        .map(|e| e.aumid.to_lowercase())
        .collect();
    let missing_count = data.refresh_missing_flags_with_apps(Some(&active_aumids));
    ImportSummary {
        added_desktop,
        added_start_menu,
        missing_count,
    }
}

#[allow(dead_code)]
pub fn import_shortcuts_from_dirs(
    data: &mut AppData,
    desktop_dirs: &[PathBuf],
    start_menu_dirs: &[PathBuf],
) -> ImportSummary {
    let (mut seen_paths, mut seen_identities, mut seen_names) = collect_seen_state(data);

    let added_desktop = scan_into_inbox_branch(
        data,
        desktop_dirs,
        false,
        InboxSource::Desktop,
        &mut seen_paths,
        &mut seen_identities,
        &mut seen_names,
    );
    let added_start_menu = scan_into_inbox_branch(
        data,
        start_menu_dirs,
        true,
        InboxSource::StartMenu,
        &mut seen_paths,
        &mut seen_identities,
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

    #[test]
    fn desktop_and_start_menu_lnk_dedup_by_target_and_args() {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

        let desk = make_temp_dir("dedup_desk");
        let sm = make_temp_dir("dedup_sm");
        let lnk_desk = desk.join("NotepadDesk.lnk");
        let lnk_sm = sm.join("NotepadStart.lnk");

        let _com = crate::shortcut::ComGuard::init();
        let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        for lnk in [&lnk_desk, &lnk_sm] {
            unsafe {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                let t_w = to_w(r"C:\Windows\System32\notepad.exe");
                link.SetPath(PCWSTR(t_w.as_ptr())).unwrap();
                let pf: IPersistFile = link.cast().unwrap();
                let p_w = to_w(&lnk.to_string_lossy());
                pf.Save(PCWSTR(p_w.as_ptr()), true).unwrap();
            }
        }

        let mut data = AppData::default();
        let summary = import_shortcuts_from_dirs(&mut data, &[desk.clone()], &[sm.clone()]);
        assert_eq!(summary.added_desktop, 1);
        assert_eq!(summary.added_start_menu, 0);

        let _ = std::fs::remove_dir_all(&desk);
        let _ = std::fs::remove_dir_all(&sm);
    }

    #[test]
    fn import_apps_folder_filters_packaged_and_dedups() {
        let mut data = AppData::default();
        let work = data.add_branch("工作");
        data.add_item_to_target(
            r"C:\Windows\System32\calc.exe",
            DropTargetNode::MainBranch(work),
        );
        data.ignored_paths
            .push("shell:AppsFolder\\Ignored.App_12345!App".to_string());

        let entries = vec![
            AppsFolderEntry {
                name: "Microsoft Store".into(),
                aumid: "Microsoft.WindowsStore_8wekyb3d8bbwe!App".into(),
                target_path: None,
                is_packaged: true,
            },
            AppsFolderEntry {
                name: "Calculator Dup".into(),
                aumid: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(),
                target_path: Some(r"C:\Windows\System32\calc.exe".into()),
                is_packaged: true,
            },
            AppsFolderEntry {
                name: "Ignored Store App".into(),
                aumid: "Ignored.App_12345!App".into(),
                target_path: None,
                is_packaged: true,
            },
            AppsFolderEntry {
                name: "Classic Win32".into(),
                aumid: r"C:\Windows\notepad.exe".into(),
                target_path: None,
                is_packaged: false,
            },
        ];

        let (mut sp, mut si, mut sn) = collect_seen_state(&data);
        let added = import_apps_folder_entries(&mut data, &entries, &mut sp, &mut si, &mut sn);
        assert_eq!(added, 1);
        let sm_branch = data
            .branches
            .iter()
            .find(|b| b.inbox_source == Some(InboxSource::StartMenu))
            .unwrap();
        assert_eq!(sm_branch.items.len(), 1);
        assert_eq!(sm_branch.items[0].name, "Microsoft Store");
        assert_eq!(
            sm_branch.items[0].path,
            "shell:AppsFolder\\Microsoft.WindowsStore_8wekyb3d8bbwe!App"
        );
    }
}
