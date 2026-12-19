//! Desktop directory sorting, context menu, volumes and trash (C-70 .. C-73).

use crate::model::{
    DesktopDirectoryView, DesktopItem, DesktopSortOrder, DesktopView, TrashView, VolumeView,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopMenuAction {
    OpenFiles,
    NewFile,
    NewFolder,
    Paste,
    SortName,
    SortModified,
    EmptyTrash,
    WallpaperSettings,
    DisplaySettings,
    PanelSettings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopMenuEntry {
    pub action: DesktopMenuAction,
    pub label: String,
    pub availability: Result<(), String>,
    pub checked: bool,
    pub destructive: bool,
}

/// Presentation order of desktop directory items. Sorting never renames or
/// moves files, and system entries (home, trash, volumes) are not part of it.
pub fn sorted_desktop_items(
    directory: &DesktopDirectoryView,
    order: DesktopSortOrder,
) -> Vec<&DesktopItem> {
    let mut items: Vec<&DesktopItem> = directory.items.iter().collect();
    let by_name = |a: &&DesktopItem, b: &&DesktopItem| {
        a.sort_key
            .to_lowercase()
            .cmp(&b.sort_key.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    };
    match order {
        DesktopSortOrder::Name => items.sort_by(by_name),
        DesktopSortOrder::Modified => items.sort_by(|a, b| match (&a.modified, &b.modified) {
            (Some(a_time), Some(b_time)) => b_time.cmp(a_time).then_with(|| by_name(a, b)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => by_name(a, b),
        }),
    }
    items
}

fn directory_writable_reason(directory: &DesktopDirectoryView) -> Option<String> {
    if directory.writable {
        None
    } else {
        Some(
            directory
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "桌面目录不可写".into()),
        )
    }
}

fn trash_reason(trash: &TrashView) -> Option<String> {
    if !trash.manageable {
        return Some(
            trash
                .unavailable_reason
                .clone()
                .unwrap_or_else(|| "回收站当前不可管理".into()),
        );
    }
    if trash.empty {
        return Some("回收站为空".into());
    }
    None
}

pub fn desktop_menu(view: &DesktopView) -> Vec<DesktopMenuEntry> {
    let writable = directory_writable_reason(&view.directory);
    let paste_reason = if let Some(reason) = &view.directory.clipboard_reason {
        Some(reason.clone())
    } else if view.directory.clipboard_files.is_empty() {
        Some("剪贴板中没有文件".into())
    } else {
        writable.clone()
    };
    let trash = trash_reason(&view.trash);
    vec![
        DesktopMenuEntry {
            action: DesktopMenuAction::OpenFiles,
            label: "打开文件".into(),
            availability: Ok(()),
            checked: false,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::NewFile,
            label: "新建文件".into(),
            availability: match &writable {
                Some(reason) => Err(reason.clone()),
                None => Ok(()),
            },
            checked: false,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::NewFolder,
            label: "新建文件夹".into(),
            availability: match &writable {
                Some(reason) => Err(reason.clone()),
                None => Ok(()),
            },
            checked: false,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::Paste,
            label: "粘贴".into(),
            availability: match &paste_reason {
                Some(reason) => Err(reason.clone()),
                None => Ok(()),
            },
            checked: false,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::SortName,
            label: "按名称排序".into(),
            availability: Ok(()),
            checked: view.sort_order == DesktopSortOrder::Name,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::SortModified,
            label: "按修改时间排序".into(),
            availability: Ok(()),
            checked: view.sort_order == DesktopSortOrder::Modified,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::EmptyTrash,
            label: "清空回收站".into(),
            availability: match &trash {
                Some(reason) => Err(reason.clone()),
                None => Ok(()),
            },
            checked: false,
            destructive: true,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::WallpaperSettings,
            label: "更换壁纸".into(),
            availability: Ok(()),
            checked: false,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::DisplaySettings,
            label: "显示设置".into(),
            availability: Ok(()),
            checked: false,
            destructive: false,
        },
        DesktopMenuEntry {
            action: DesktopMenuAction::PanelSettings,
            label: "面板设置".into(),
            availability: Ok(()),
            checked: false,
            destructive: false,
        },
    ]
}

/// Mounted volumes approved for this login. Unmounted or unauthorized volumes
/// are never shown; a mounted volume that Files cannot traverse stays visible
/// as disabled with its reason instead of falling back to another target.
pub fn desktop_volumes(view: &DesktopView) -> Vec<(&VolumeView, Result<(), String>)> {
    view.volumes
        .iter()
        .filter(|volume| volume.mounted)
        .map(|volume| {
            let availability = if volume.openable {
                Ok(())
            } else {
                Err(volume
                    .reason
                    .clone()
                    .unwrap_or_else(|| "当前登录无权打开此卷".into()))
            };
            (volume, availability)
        })
        .collect()
}

pub fn volume_availability(volume: &VolumeView) -> Result<(), String> {
    if !volume.mounted {
        return Err("卷已卸载".into());
    }
    if volume.openable {
        Ok(())
    } else {
        Err(volume
            .reason
            .clone()
            .unwrap_or_else(|| "当前登录无权打开此卷".into()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashConfirmation {
    pub scope_items: Vec<String>,
    pub warning: String,
    pub revision: u64,
}

/// Builds the confirmation scope for emptying the trash (C-73).
pub fn trash_confirmation(trash: &TrashView) -> Result<TrashConfirmation, String> {
    if let Some(reason) = trash_reason(trash) {
        return Err(reason);
    }
    Ok(TrashConfirmation {
        scope_items: trash.scope_items.clone(),
        warning: format!("将永久删除以下 {} 项，无法恢复。", trash.scope_items.len()),
        revision: trash.revision,
    })
}

/// Confirms only the exact scope that was displayed. If the trash revision
/// changed since the dialog opened, the user must confirm again.
pub fn confirm_trash(
    trash: &TrashView,
    displayed_revision: u64,
) -> Result<TrashConfirmation, String> {
    let confirmation = trash_confirmation(trash)?;
    if confirmation.revision != displayed_revision {
        return Err("回收站范围已变化，请重新确认".into());
    }
    Ok(confirmation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{DesktopItemId, VolumeId};
    use crate::model::{ClipboardFileItem, DesktopItemKind, TrashView, WallpaperView};
    use chrono::{TimeZone, Utc};

    fn item(id: &str, name: &str, sort_key: &str, modified: Option<(u32, u32)>) -> DesktopItem {
        DesktopItem {
            id: DesktopItemId::from(id),
            name: name.into(),
            sort_key: sort_key.into(),
            kind: DesktopItemKind::File,
            modified: modified
                .map(|(day, hour)| Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap()),
            location: format!("/home/user/Desktop/{name}"),
        }
    }

    fn desktop() -> DesktopView {
        DesktopView {
            wallpaper: WallpaperView {
                readable: false,
                source: None,
                reason: Some("壁纸资源不可读".into()),
            },
            directory: DesktopDirectoryView {
                location: "/home/user/Desktop".into(),
                writable: true,
                read_only_reason: None,
                items: vec![
                    item("b", "报告", "报告", Some((10, 8))),
                    item("a", "alpha", "alpha", Some((12, 8))),
                    item("c", "未知", "未知", None),
                    item("d", "beta", "beta", Some((12, 8))),
                ],
                clipboard_files: vec![ClipboardFileItem {
                    source_location: "/home/user/alpha".into(),
                    name: "alpha".into(),
                }],
                clipboard_reason: None,
            },
            trash: TrashView {
                manageable: true,
                empty: false,
                scope_items: vec!["旧文件".into(), "草稿".into()],
                unavailable_reason: None,
                revision: 3,
            },
            volumes: vec![
                VolumeView {
                    id: VolumeId::from("usb"),
                    name: "资料盘".into(),
                    mount_location: "/media/user/资料盘".into(),
                    mounted: true,
                    openable: true,
                    reason: None,
                },
                VolumeView {
                    id: VolumeId::from("locked"),
                    name: "私有盘".into(),
                    mount_location: "/media/user/私有盘".into(),
                    mounted: true,
                    openable: false,
                    reason: Some("无遍历权限".into()),
                },
                VolumeView {
                    id: VolumeId::from("gone"),
                    name: "已拔除".into(),
                    mount_location: "/media/user/已拔除".into(),
                    mounted: false,
                    openable: true,
                    reason: None,
                },
            ],
            home_location: "/home/user".into(),
            sort_order: DesktopSortOrder::Name,
        }
    }

    #[test]
    fn name_sort_is_localized_and_case_insensitive() {
        let view = desktop();
        let order: Vec<&str> = sorted_desktop_items(&view.directory, DesktopSortOrder::Name)
            .iter()
            .map(|item| item.name.as_str())
            .collect();
        assert_eq!(order, vec!["alpha", "beta", "报告", "未知"]);
    }

    #[test]
    fn modified_sort_is_newest_first_with_ties_by_name_and_unknown_last() {
        let view = desktop();
        let order: Vec<&str> = sorted_desktop_items(&view.directory, DesktopSortOrder::Modified)
            .iter()
            .map(|item| item.name.as_str())
            .collect();
        // alpha and beta share 2026-12-12 08:00 -> name tie-break.
        assert_eq!(order, vec!["alpha", "beta", "报告", "未知"]);
    }

    #[test]
    fn menu_disables_paste_and_trash_with_reasons() {
        let mut view = desktop();
        view.directory.clipboard_files.clear();
        view.trash.empty = true;
        view.directory.writable = false;
        view.directory.read_only_reason = Some("只读桌面目录".into());
        let menu = desktop_menu(&view);
        let find =
            |action: DesktopMenuAction| menu.iter().find(|entry| entry.action == action).unwrap();
        assert_eq!(
            find(DesktopMenuAction::Paste).availability,
            Err("剪贴板中没有文件".into())
        );
        assert_eq!(
            find(DesktopMenuAction::NewFile).availability,
            Err("只读桌面目录".into())
        );
        assert_eq!(
            find(DesktopMenuAction::EmptyTrash).availability,
            Err("回收站为空".into())
        );
        // System entries stay available even when the directory is read-only
        // or the wallpaper cannot be read.
        assert!(find(DesktopMenuAction::OpenFiles).availability.is_ok());
        assert!(find(DesktopMenuAction::WallpaperSettings)
            .availability
            .is_ok());
        assert!(find(DesktopMenuAction::PanelSettings).availability.is_ok());
    }

    #[test]
    fn trash_confirmation_requires_matching_revision_and_scope() {
        let view = desktop();
        let confirmation = trash_confirmation(&view.trash).unwrap();
        assert_eq!(confirmation.scope_items.len(), 2);
        assert!(confirmation.warning.contains("永久删除"));

        assert!(confirm_trash(&view.trash, 3).is_ok());
        let stale = confirm_trash(&view.trash, 2).unwrap_err();
        assert!(stale.contains("重新确认"));

        let mut empty = view.trash.clone();
        empty.empty = true;
        assert!(trash_confirmation(&empty).is_err());
        let mut unmanaged = view.trash.clone();
        unmanaged.manageable = false;
        assert!(trash_confirmation(&unmanaged).is_err());
    }

    #[test]
    fn only_mounted_volumes_are_listed_and_unopenable_stays_disabled() {
        let view = desktop();
        let volumes = desktop_volumes(&view);
        assert_eq!(volumes.len(), 2);
        assert!(volumes[0].1.is_ok());
        assert_eq!(volumes[1].1, Err("无遍历权限".into()));
    }
}
