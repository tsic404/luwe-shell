use chrono::{TimeZone, Utc};
use luwe_shell_core::ids::*;
use luwe_shell_core::intent::PanelApplyScope;
use luwe_shell_core::model::*;
use luwe_shell_core::shell::{FocusSource, LauncherPane, ShellController};

use crate::config::Scenario;

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap()
}

fn output(id: &str, name: &str, width: f64, height: f64, authorized: bool) -> OutputView {
    OutputView {
        id: OutputId::from(id),
        name: name.into(),
        logical_size: Size::new(width, height),
        scale: 1.0,
        enabled: true,
        authorized,
    }
}

fn workspace(
    id: &str,
    name: &str,
    marker: &str,
    active: bool,
    count: Option<u32>,
) -> WorkspaceView {
    WorkspaceView {
        id: WorkspaceId::from(id),
        name: name.into(),
        short_marker: marker.into(),
        scope: WorkspaceScope::Global,
        active,
        switchable: true,
        read_only_reason: None,
        window_count: count,
    }
}

fn window(
    id: &str,
    app_id: &str,
    app_name: &str,
    title: &str,
    workspace_id: &str,
    output_id: &str,
    focused: bool,
) -> WindowView {
    WindowView {
        id: WindowId::from(id),
        title: Some(title.into()),
        app_id: AppId::from(app_id),
        app_name: app_name.into(),
        workspace_id: WorkspaceId::from(workspace_id),
        output_id: OutputId::from(output_id),
        activation_scope: WorkspaceScope::Global,
        minimized: false,
        hidden: false,
        paused: false,
        focused,
        readable: true,
        activatable: true,
        read_only_reason: None,
        generation: 1,
    }
}

fn app(
    id: &str,
    name: &str,
    keywords: &[&str],
    categories: &[AppCategory],
    visible: bool,
    launchable: bool,
    invalid_reason: Option<&str>,
) -> AppEntry {
    AppEntry {
        app_id: AppId::from(id),
        name: name.into(),
        sort_key: name.into(),
        keywords: keywords.iter().map(|keyword| keyword.to_string()).collect(),
        categories: categories.to_vec(),
        icon_name: None,
        visible,
        launchable,
        invalid_reason: invalid_reason.map(str::to_string),
    }
}

fn default_apps() -> Vec<AppEntry> {
    let mut apps = vec![
        app(
            "files",
            "文件",
            &["files", "文件管理", "目录"],
            &[AppCategory::System, AppCategory::Utility],
            true,
            true,
            None,
        ),
        app(
            "terminal",
            "终端",
            &["terminal", "shell", "命令行"],
            &[
                AppCategory::System,
                AppCategory::Development,
                AppCategory::Utility,
            ],
            true,
            true,
            None,
        ),
        app(
            "editor",
            "编辑器",
            &["editor", "文本", "代码"],
            &[AppCategory::Development, AppCategory::Utility],
            true,
            true,
            None,
        ),
        app(
            "browser",
            "浏览器",
            &["browser", "web", "网络"],
            &[AppCategory::Network],
            true,
            true,
            None,
        ),
        app(
            "settings",
            "设置",
            &["settings", "偏好", "系统"],
            &[AppCategory::Settings, AppCategory::System],
            true,
            true,
            None,
        ),
        app("notes", "笔记", &["notes", "记事"], &[], true, true, None),
        app(
            "music",
            "音乐",
            &["music", "音频"],
            &[AppCategory::AudioVideo, AppCategory::Audio],
            true,
            true,
            None,
        ),
        app(
            "photos",
            "图像",
            &["photos", "图片", "图形"],
            &[AppCategory::Graphics, AppCategory::AudioVideo],
            true,
            true,
            None,
        ),
        app(
            "calculator",
            "计算器",
            &["calculator", "算术"],
            &[AppCategory::Utility],
            true,
            true,
            None,
        ),
        app(
            "hidden-tool",
            "隐藏工具",
            &["hidden"],
            &[AppCategory::Utility],
            false,
            true,
            None,
        ),
    ];
    for (app_id, icon_name) in [
        ("files", "system-file-manager"),
        ("terminal", "utilities-terminal"),
        ("editor", "accessories-text-editor"),
        ("browser", "web-browser"),
        ("settings", "preferences-system"),
        ("music", "audio-x-generic"),
        ("photos", "image-x-generic"),
        ("calculator", "accessories-calculator"),
    ] {
        if let Some(entry) = apps
            .iter_mut()
            .find(|entry| entry.app_id.as_str() == app_id)
        {
            entry.icon_name = Some(icon_name.into());
        }
    }
    apps
}

fn default_settings_subpanels() -> Vec<SettingsSubpanel> {
    vec![
        SettingsSubpanel {
            id: SettingsSubpanelId::from("display"),
            title: "显示".into(),
            keywords: vec!["亮度".into(), "分辨率".into(), "缩放".into(), "屏幕".into()],
            available: true,
            invalid_reason: None,
        },
        SettingsSubpanel {
            id: SettingsSubpanelId::from("network"),
            title: "网络".into(),
            keywords: vec!["wifi".into(), "无线".into(), "连接".into()],
            available: true,
            invalid_reason: None,
        },
        SettingsSubpanel {
            id: SettingsSubpanelId::from("accounts"),
            title: "账号与 Seat 管理".into(),
            keywords: vec!["账号".into(), "seat".into(), "席位".into()],
            available: true,
            invalid_reason: None,
        },
        SettingsSubpanel {
            id: SettingsSubpanelId::from("sound"),
            title: "声音".into(),
            keywords: vec!["音量".into(), "输出".into(), "输入".into()],
            available: true,
            invalid_reason: None,
        },
    ]
}

fn default_desktop(empty: bool, partial: bool) -> DesktopView {
    let items = if empty {
        Vec::new()
    } else {
        vec![
            DesktopItem {
                id: DesktopItemId::from("item-report"),
                name: "季度报告.txt".into(),
                sort_key: "季度报告.txt".into(),
                kind: DesktopItemKind::File,
                modified: Some(Utc.with_ymd_and_hms(2026, 12, 17, 9, 30, 0).unwrap()),
                location: "/home/user/Desktop/季度报告.txt".into(),
            },
            DesktopItem {
                id: DesktopItemId::from("item-notes"),
                name: "随手记.md".into(),
                sort_key: "随手记.md".into(),
                kind: DesktopItemKind::File,
                modified: Some(Utc.with_ymd_and_hms(2026, 12, 18, 8, 15, 0).unwrap()),
                location: "/home/user/Desktop/随手记.md".into(),
            },
            DesktopItem {
                id: DesktopItemId::from("item-assets"),
                name: "光谱素材".into(),
                sort_key: "光谱素材".into(),
                kind: DesktopItemKind::Folder,
                modified: None,
                location: "/home/user/Desktop/光谱素材".into(),
            },
        ]
    };
    DesktopView {
        wallpaper: if partial {
            WallpaperView {
                readable: false,
                source: None,
                reason: Some("壁纸资源不可读，已改用主题纯色".into()),
            }
        } else {
            WallpaperView {
                readable: true,
                source: Some("wallpaper://default".into()),
                reason: None,
            }
        },
        directory: DesktopDirectoryView {
            location: "/home/user/Desktop".into(),
            writable: !partial,
            read_only_reason: partial.then(|| "桌面目录为只读".into()),
            items,
            clipboard_files: if partial || empty {
                Vec::new()
            } else {
                vec![ClipboardFileItem {
                    source_location: "/home/user/Desktop/随手记.md".into(),
                    name: "随手记.md".into(),
                }]
            },
            clipboard_reason: partial.then(|| "桌面目录只读，无法粘贴".into()),
        },
        trash: TrashView {
            manageable: !partial,
            empty,
            scope_items: if empty {
                Vec::new()
            } else {
                vec![
                    "旧草稿.txt".into(),
                    "截图-12-16.png".into(),
                    "临时下载/".into(),
                ]
            },
            unavailable_reason: partial.then(|| "文件管理器未确认回收站管理权限".into()),
            revision: 7,
        },
        volumes: if empty {
            Vec::new()
        } else {
            vec![
                VolumeView {
                    id: VolumeId::from("data"),
                    name: "资料盘".into(),
                    mount_location: "/media/user/资料盘".into(),
                    mounted: true,
                    openable: true,
                    reason: None,
                },
                VolumeView {
                    id: VolumeId::from("private"),
                    name: "私有盘".into(),
                    mount_location: "/media/user/私有盘".into(),
                    mounted: true,
                    openable: !partial,
                    reason: partial.then(|| "当前登录无遍历权限".into()),
                },
            ]
        },
        home_location: "/home/user".into(),
        sort_order: DesktopSortOrder::Name,
    }
}

fn default_notification_prefs(empty: bool, partial: bool) -> NotificationPreferencesView {
    NotificationPreferencesView {
        banner_disabled: if partial {
            vec![AppIdentity::new("files.desktop", "main")]
        } else {
            Vec::new()
        },
        dnd: DndPreferences {
            manual: false,
            schedule: if empty {
                None
            } else {
                Some(DndSchedule {
                    enabled: true,
                    start_weekdays: vec![5],
                    start_minute: 22 * 60,
                    end_minute: 7 * 60,
                })
            },
            confirmed_revision: Some(3),
            save_failure_reason: None,
        },
        privacy_entry: if partial {
            SettingsEntryState::Unavailable("Settings 未发布通知与隐私入口".into())
        } else {
            SettingsEntryState::Available
        },
    }
}

fn audio_device(
    id: &str,
    name: &str,
    direction: AudioDirection,
    scope: AudioScope,
    writable: bool,
    disabled_reason: Option<&str>,
) -> AudioDeviceView {
    AudioDeviceView {
        id: AudioDeviceId::from(id),
        name: name.into(),
        direction,
        scope,
        revision: 4,
        writable,
        disabled_reason: disabled_reason.map(str::to_string),
    }
}

fn default_audio(empty: bool, offline: bool) -> AudioView {
    if empty {
        return AudioView {
            routes: vec![AudioRouteView {
                direction: AudioDirection::Output,
                scope: AudioScope::Login,
                current: None,
                devices: Vec::new(),
                read_authorized: true,
                offline: false,
                last_observed: None,
                write_reason: None,
                revision: 1,
            }],
            terminal_revision: None,
        };
    }
    AudioView {
        routes: vec![
            AudioRouteView {
                direction: AudioDirection::Output,
                scope: AudioScope::Login,
                current: Some(AudioDeviceId::from("speaker")),
                devices: vec![
                    audio_device(
                        "speaker",
                        "内置扬声器",
                        AudioDirection::Output,
                        AudioScope::Login,
                        true,
                        None,
                    ),
                    audio_device(
                        "usb-headset",
                        "USB 耳机",
                        AudioDirection::Output,
                        AudioScope::Login,
                        true,
                        None,
                    ),
                    audio_device(
                        "hdmi",
                        "HDMI 显示器",
                        AudioDirection::Output,
                        AudioScope::Login,
                        false,
                        Some("当前登录无权切换此输出"),
                    ),
                ],
                read_authorized: true,
                offline,
                last_observed: Some(AudioDeviceId::from("speaker")),
                write_reason: offline.then(|| "音频后端离线".into()),
                revision: 4,
            },
            AudioRouteView {
                direction: AudioDirection::Input,
                scope: AudioScope::Login,
                current: Some(AudioDeviceId::from("mic")),
                devices: vec![
                    audio_device(
                        "mic",
                        "内置麦克风",
                        AudioDirection::Input,
                        AudioScope::Login,
                        true,
                        None,
                    ),
                    audio_device(
                        "headset-mic",
                        "USB 耳机麦克风",
                        AudioDirection::Input,
                        AudioScope::Login,
                        true,
                        None,
                    ),
                ],
                read_authorized: true,
                offline,
                last_observed: Some(AudioDeviceId::from("mic")),
                write_reason: offline.then(|| "音频后端离线".into()),
                revision: 4,
            },
        ],
        terminal_revision: None,
    }
}

fn default_brightness(empty: bool, partial: bool) -> Option<BrightnessView> {
    if empty {
        return None;
    }
    Some(BrightnessView {
        output_id: OutputId::from("a1"),
        output_name: "内置屏".into(),
        value_percent: 55,
        shared_effect: false,
        scope_label: "本登录".into(),
        read_authorized: true,
        write: if partial {
            BrightnessWrite::ReadOnly
        } else {
            BrightnessWrite::Writable {
                min: 10,
                max: 100,
                step: 5,
            }
        },
        write_reason: partial.then(|| "当前登录仅有亮度读取权限".into()),
        offline: false,
        revision: 3,
        terminal_revision: None,
    })
}

fn default_media(empty: bool, partial: bool) -> MediaView {
    if empty {
        return MediaView::Hidden {
            reason: "无媒体能力".into(),
        };
    }
    MediaView::Visible {
        players: vec![
            MediaPlayerView {
                id: MediaPlayerId::from("music"),
                name: "音乐".into(),
                title: Some("夜航 · 第三乐章".into()),
                state: PlaybackState::Playing,
                allowed_actions: vec![MediaAction::Pause, MediaAction::Next, MediaAction::Previous],
                revision: 6,
                controllable: !partial,
                read_only_reason: partial.then(|| "当前登录仅有媒体读取权限".into()),
            },
            MediaPlayerView {
                id: MediaPlayerId::from("browser"),
                name: "浏览器".into(),
                title: Some("环境音 · 雨声".into()),
                state: PlaybackState::Paused,
                allowed_actions: vec![MediaAction::Play, MediaAction::Next],
                revision: 2,
                controllable: !partial,
                read_only_reason: partial.then(|| "当前登录仅有媒体读取权限".into()),
            },
        ],
        capability_reason: None,
    }
}

fn default_capture(empty: bool, partial: bool, recording: bool) -> CaptureView {
    CaptureView {
        screenshot_capability: if empty {
            CaptureCapability::Disabled("门户未提供截图能力".into())
        } else {
            CaptureCapability::Available
        },
        recording_capability: if empty || partial {
            CaptureCapability::Disabled("录制端未就绪".into())
        } else {
            CaptureCapability::Available
        },
        screenshot_attempt: if empty {
            CaptureAttempt::Idle
        } else if recording {
            CaptureAttempt::Completed
        } else {
            CaptureAttempt::Idle
        },
        screenshot_result: recording.then(|| ScreenshotResult {
            file_name: "截图-2026-12-18-18-00.png".into(),
            location: "/home/user/Pictures/截图-2026-12-18-18-00.png".into(),
            revision: 9,
        }),
        recording: RecordingView {
            state: if recording {
                RecordingState::Recording
            } else {
                RecordingState::Idle
            },
            target: recording.then(|| "内置屏".into()),
            started_at: recording.then(now),
            revision: 8,
        },
        revision: 9,
    }
}

fn default_sharing(empty: bool, partial: bool) -> Vec<SharingView> {
    if empty {
        return Vec::new();
    }
    if partial {
        return vec![SharingView {
            id: SharingId::from("share-app"),
            kind: SharingKind::ApplicationShare,
            source_name: "文件".into(),
            mode: SharingMode::PendingStop,
            stop_revision: 5,
            stop_action_label: "停止本次共享".into(),
            controllable: true,
            stop_unavailable_reason: None,
        }];
    }
    vec![
        SharingView {
            id: SharingId::from("share-remote"),
            kind: SharingKind::RemoteAssist,
            source_name: "工作站 A".into(),
            mode: SharingMode::CoControl,
            stop_revision: 4,
            stop_action_label: "停止本次共享".into(),
            controllable: true,
            stop_unavailable_reason: None,
        },
        SharingView {
            id: SharingId::from("share-app"),
            kind: SharingKind::ApplicationShare,
            source_name: "文件".into(),
            mode: SharingMode::ViewOnly,
            stop_revision: 5,
            stop_action_label: "停止本次共享".into(),
            controllable: true,
            stop_unavailable_reason: None,
        },
    ]
}

fn base_snapshot(width: f64, height: f64, empty: bool, partial: bool) -> ShellSnapshot {
    let mut windows = Vec::new();
    if !empty {
        windows = vec![
            window("files-1", "files", "文件", "主目录", "work", "a1", true),
            window("files-2", "files", "文件", "光谱素材", "work", "a1", false),
            window(
                "term-1",
                "terminal",
                "终端",
                "终端 — 构建日志",
                "work",
                "a1",
                false,
            ),
            window(
                "editor-1",
                "editor",
                "编辑器",
                "README.md",
                "work",
                "a1",
                false,
            ),
        ];
    }
    let focused = if empty {
        None
    } else {
        Some(WindowId::from("files-1"))
    };
    let workspaces = if empty {
        vec![workspace("work", "工作", "━━━", true, Some(0))]
    } else {
        vec![
            workspace("work", "工作", "━━━", true, Some(4)),
            workspace("read", "阅读", "•", false, Some(1)),
            workspace("media", "影音", "•", false, None),
        ]
    };
    let panel_placements = if partial {
        vec![
            PanelPlacement {
                output_id: OutputId::from("a1"),
                edge: PanelEdge::Bottom,
                thickness: PanelThickness::Standard,
                thickness_px: 48.0,
                confirmed: true,
                rejection_reason: None,
                placeholder_confirmed: true,
                placeholder_reason: None,
            },
            PanelPlacement {
                output_id: OutputId::from("a2"),
                edge: PanelEdge::Bottom,
                thickness: PanelThickness::Standard,
                thickness_px: 48.0,
                confirmed: false,
                rejection_reason: Some("外接屏未获面板呈现授权".into()),
                placeholder_confirmed: false,
                placeholder_reason: Some("占位未获确认".into()),
            },
        ]
    } else {
        vec![PanelPlacement {
            output_id: OutputId::from("a1"),
            edge: PanelEdge::Bottom,
            thickness: PanelThickness::Standard,
            thickness_px: 48.0,
            confirmed: true,
            rejection_reason: None,
            placeholder_confirmed: true,
            placeholder_reason: None,
        }]
    };
    let placeholders = vec![PanelPlaceholder {
        output_id: OutputId::from("a1"),
        edge: PanelEdge::Bottom,
        thickness_px: 48.0,
        confirmed: true,
    }];
    let mut apps = if empty { Vec::new() } else { default_apps() };
    if partial {
        apps.push(app(
            "broken",
            "已移除应用",
            &["broken"],
            &[AppCategory::Utility],
            true,
            false,
            Some("桌面项指向的 Exec 不存在"),
        ));
    }
    let settings_subpanels = if empty {
        None
    } else if partial {
        let mut panels = default_settings_subpanels();
        panels.push(SettingsSubpanel {
            id: SettingsSubpanelId::from("bluetooth"),
            title: "蓝牙".into(),
            keywords: vec!["蓝牙".into(), "配对".into()],
            available: false,
            invalid_reason: Some("服务尚未发布蓝牙子面板".into()),
        });
        Some(panels)
    } else {
        Some(default_settings_subpanels())
    };
    ShellSnapshot {
        login: LoginRef::new("login-a", 1),
        seat: SeatRef::new("seat-1", 1),
        view: ViewRef::new(1, 42),
        now: now(),
        layout: LayoutView {
            view: ViewRef::new(1, 42),
            outputs: vec![
                output("a1", "内置屏", width, height, true),
                output("a2", "外接屏", 1280.0, 720.0, !partial),
            ],
            workspaces,
            windows,
            focused_window: focused,
            current_workspace: Some(WorkspaceId::from("work")),
            per_output_current: Vec::new(),
            primary_output: Some(OutputId::from("a1")),
            placeholders,
        },
        panel_preferences: PanelPreferences::default(),
        panel_placements,
        desktop: default_desktop(empty, partial),
        launcher: LauncherView {
            apps,
            pinned: if empty {
                Vec::new()
            } else {
                vec![
                    AppId::from("files"),
                    AppId::from("terminal"),
                    AppId::from("settings"),
                ]
            },
            recent: if empty {
                Vec::new()
            } else {
                vec![AppId::from("editor"), AppId::from("browser")]
            },
            settings_subpanels,
            settings_entry_available: !empty && !partial,
            settings_entry_reason: partial.then(|| "部分设置子面板当前不可达".into()),
            hotkey: if partial {
                HotkeyRegistration::Conflict("Super 已被系统组合保留".into())
            } else {
                HotkeyRegistration::Registered
            },
            session_actions: vec![
                SessionAction {
                    kind: SessionActionKind::Lock,
                    label: "锁屏".into(),
                    available: true,
                    unavailable_reason: None,
                },
                SessionAction {
                    kind: SessionActionKind::Logout,
                    label: "退出登录".into(),
                    available: !partial,
                    unavailable_reason: partial.then(|| "系统未开放退出此登录".into()),
                },
            ],
        },
        notifications: default_notification_prefs(empty, partial),
        quick: QuickSettingsView {
            network_label: if partial {
                "网络后端离线".into()
            } else if empty {
                "未连接".into()
            } else {
                "LUWE-Guest".into()
            },
            network_offline: partial || empty,
            battery_percent: if empty { None } else { Some(82) },
            session_volume_percent: if empty { None } else { Some(60) },
            audio: default_audio(empty, partial),
            brightness: default_brightness(empty, partial),
            media: default_media(empty, partial),
            capture: default_capture(empty, partial, false),
            sharing: default_sharing(empty, partial),
            sound_settings_direct: CaptureCapability::Disabled("本版未开放".into()),
            revision: 5,
        },
        formatting: FormattingContext {
            language_preferences: vec!["zh-Hans-CN".into()],
            region: "CN".into(),
            time_zone: "Asia/Shanghai".into(),
            hour_cycle: "h23".into(),
            locale_data_version: None,
            tzdb_version: None,
            date_style: DateStyle::Short,
            time_style: TimeStyle::Short,
        },
        display: DisplayPreferences::default(),
        locked: false,
        trusted_surface: false,
        presentation_authorized: true,
    }
}

fn ready_snapshot() -> ShellSnapshot {
    base_snapshot(1280.0, 800.0, false, false)
}

/// Bundled service projection for the formal entry. Layout identity is applied
/// separately by `formal::apply_assembly`; capture facts start unverified
/// until the login-scoped capture boundary confirms them, and the demo
/// brightness value stays out of the formal read model until a verified
/// output projection is supplied through the startup seam.
pub(crate) fn formal_read_model(login_generation: u64) -> ShellSnapshot {
    let mut snapshot = ready_snapshot();
    snapshot.login.generation = login_generation;
    snapshot.quick.brightness = None;
    snapshot.quick.capture = crate::capture::unverified_capture_view();
    snapshot
}

/// Explicit demo fixture for the formal entry's screenshot/demo outputs. It is
/// the only place simulated outputs enter the formal input; real Seatloom
/// facts arrive through `formal::prepare_with_startup_outputs`.
pub(crate) fn fixture_login_outputs(
    snapshot: &ShellSnapshot,
) -> Vec<crate::formal::VerifiedOutput> {
    snapshot
        .layout
        .outputs
        .iter()
        .map(|output| crate::formal::VerifiedOutput {
            output_id: output.id.as_str().to_string(),
            logical_size: output.logical_size,
            enabled: output.enabled,
            authorized: output.authorized,
        })
        .collect()
}

fn compact_snapshot() -> ShellSnapshot {
    base_snapshot(640.0, 480.0, false, false)
}

fn taskbar_snapshot(shared: bool) -> ShellSnapshot {
    let mut snapshot = base_snapshot(488.0, 480.0, false, false);
    snapshot.layout.windows = vec![
        window(
            "term-1",
            "terminal",
            "终端",
            "构建日志",
            "work",
            "a1",
            false,
        ),
        window(
            "editor-1",
            "editor",
            "编辑器",
            "README.md",
            "work",
            "a1",
            false,
        ),
        window("files-1", "files", "文件", "主目录", "work", "a1", true),
        window("files-2", "files", "文件", "光谱素材", "work", "a1", false),
        window("notes-1", "notes", "笔记", "会议记录", "work", "a1", false),
    ];
    snapshot.layout.focused_window = Some(WindowId::from("files-1"));
    snapshot.launcher.pinned = vec![AppId::from("settings"), AppId::from("browser")];
    snapshot.quick.sharing = if shared {
        vec![SharingView {
            id: SharingId::from("share-remote"),
            kind: SharingKind::RemoteAssist,
            source_name: "工作站 A".into(),
            mode: SharingMode::CoControl,
            stop_revision: 4,
            stop_action_label: "停止本次共享".into(),
            controllable: true,
            stop_unavailable_reason: None,
        }]
    } else {
        Vec::new()
    };
    snapshot
}

fn partial_panel_snapshot() -> ShellSnapshot {
    let mut snapshot = ready_snapshot();
    snapshot.panel_placements = vec![
        PanelPlacement {
            output_id: OutputId::from("a1"),
            edge: PanelEdge::Left,
            thickness: PanelThickness::Thin,
            thickness_px: 44.0,
            confirmed: true,
            rejection_reason: None,
            placeholder_confirmed: true,
            placeholder_reason: None,
        },
        PanelPlacement {
            output_id: OutputId::from("a2"),
            edge: PanelEdge::Left,
            thickness: PanelThickness::Thin,
            thickness_px: 44.0,
            confirmed: false,
            rejection_reason: Some("合成器拒绝外接屏的面板呈现".into()),
            placeholder_confirmed: false,
            placeholder_reason: Some("占位未获确认".into()),
        },
    ];
    snapshot
}

fn notification_input(
    replaces_id: u64,
    desktop_id: &str,
    app_name: &str,
    summary: &str,
    body: &str,
    at: chrono::DateTime<Utc>,
    expire_ms: i32,
) -> NotificationInput {
    NotificationInput {
        replaces_id,
        sender: AppIdentity::new(desktop_id, "main"),
        app_name: app_name.into(),
        summary: summary.into(),
        body: body.into(),
        actions: vec![
            NotificationAction {
                key: "default".into(),
                label: "打开".into(),
            },
            NotificationAction {
                key: "dismiss".into(),
                label: "知道了".into(),
            },
        ],
        expire_timeout_ms: expire_ms,
        transient: false,
        timestamp: at,
    }
}

fn seed_notifications(controller: &mut ShellController, dismiss_banners: bool) {
    let base = now();
    controller.notify(notification_input(
        0,
        "files.desktop",
        "文件",
        "后台复制完成",
        "已将 3 个项目复制到「光谱素材」",
        base,
        0,
    ));
    controller.notify(notification_input(
        0,
        "terminal.desktop",
        "终端",
        "长任务已结束",
        "构建 luwe-shell 成功（0 警告）",
        base + chrono::Duration::seconds(30),
        0,
    ));
    if dismiss_banners {
        controller.dismiss_all_banners();
    }
}

/// Configures the controller for the selected scenario. Returns the theme and
/// whether the recovery notice should be shown.
pub fn configure(controller: &mut ShellController, scenario: Scenario) -> (ThemeMode, bool) {
    match scenario {
        Scenario::Loading => {
            controller.begin_loading();
            return (ThemeMode::Light, false);
        }
        Scenario::Error => {
            controller.report_error("无法连接本登录的合成器（Seatloom 无响应）".into());
            return (ThemeMode::Light, false);
        }
        _ => {}
    }

    let snapshot = match scenario {
        Scenario::Empty => base_snapshot(1280.0, 800.0, true, false),
        Scenario::Partial => base_snapshot(1280.0, 800.0, false, true),
        Scenario::Compact
        | Scenario::LauncherHome
        | Scenario::LauncherSearch
        | Scenario::LauncherNoMatch
        | Scenario::LauncherAllApps
        | Scenario::LauncherCalculator
        | Scenario::LauncherCalculatorError
        | Scenario::LauncherSettings
        | Scenario::LauncherSettingsUnavailable
        | Scenario::WindowSwitcher
        | Scenario::Workspaces
        | Scenario::WorkspacesLost
        | Scenario::Notifications
        | Scenario::NotificationsDnd
        | Scenario::NotificationPrivacy
        | Scenario::QuickSettings
        | Scenario::AudioDevices
        | Scenario::AudioOffline
        | Scenario::SharingDetails
        | Scenario::PanelSettings
        | Scenario::PanelSettingsPartial
        | Scenario::SessionMenu
        | Scenario::Calendar
        | Scenario::DesktopMenu
        | Scenario::EmptyTrash => {
            if matches!(
                scenario,
                Scenario::AudioOffline | Scenario::PanelSettingsPartial
            ) {
                base_snapshot(640.0, 480.0, false, true)
            } else {
                compact_snapshot()
            }
        }
        Scenario::TaskbarOverflow | Scenario::TaskbarShared | Scenario::TaskOverflow => {
            taskbar_snapshot(scenario == Scenario::TaskbarShared)
        }
        _ => ready_snapshot(),
    };

    let mut snapshot = snapshot;
    match scenario {
        Scenario::Dark => snapshot.display.theme = ThemeMode::Dark,
        Scenario::HighContrast => snapshot.display.theme = ThemeMode::HighContrast,
        Scenario::ReducedTransparency => {
            snapshot.display.reduce_transparency = true;
        }
        Scenario::ReducedMotion => {}
        Scenario::NotificationsDnd => {
            snapshot.now = Utc.with_ymd_and_hms(2026, 12, 18, 15, 0, 0).unwrap();
        }
        Scenario::LauncherSettingsUnavailable => {
            snapshot.launcher.settings_subpanels = None;
            snapshot.launcher.settings_entry_reason = Some("Settings 尚未响应".into());
        }
        Scenario::AudioOffline => {
            if let Some(route) = snapshot.quick.audio.routes.first_mut() {
                route.offline = true;
                route.write_reason = Some("音频后端离线".into());
            }
        }
        _ => {}
    }
    let theme = snapshot.display.theme;
    controller.apply_snapshot(snapshot);

    match scenario {
        Scenario::LauncherHome => {
            controller.open_launcher(FocusSource::PanelLaunch);
        }
        Scenario::LauncherSearch => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_query("终端");
        }
        Scenario::LauncherNoMatch => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_query("不存在的应用");
        }
        Scenario::LauncherAllApps => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_pane(LauncherPane::AllApps);
            controller.set_launcher_category(Some(AppCategory::System));
        }
        Scenario::LauncherCalculator => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_pane(LauncherPane::Calculator);
            controller.set_calculator_input("2*(3+4)");
        }
        Scenario::LauncherCalculatorError => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_pane(LauncherPane::Calculator);
            controller.set_calculator_input("8/0");
        }
        Scenario::LauncherSettings => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_pane(LauncherPane::Settings);
            controller.set_launcher_query("亮度");
        }
        Scenario::LauncherSettingsUnavailable => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_pane(LauncherPane::Settings);
        }
        Scenario::WindowSwitcher => {
            controller.open_launcher(FocusSource::PanelLaunch);
            controller.set_launcher_query("终端");
            controller.open_window_picker_from_launcher();
        }
        Scenario::TaskGroup => {
            controller.open_task_group(
                AppId::from("files"),
                FocusSource::PanelTaskGroup(AppId::from("files")),
            );
        }
        Scenario::TaskOverflow => {
            controller.open_task_overflow(FocusSource::PanelTaskGroup(AppId::from("settings")));
        }
        Scenario::Workspaces => {
            controller.open_workspace_overview(FocusSource::PanelWorkspace);
        }
        Scenario::WorkspacesLost => {
            controller.open_workspace_overview(FocusSource::PanelWorkspace);
            let entries = controller.workspace_entries();
            if let Some(read) = entries.iter().find(|entry| entry.name == "阅读") {
                controller.preselect_workspace(read);
                let _ = controller.confirm_workspace(read);
            }
            let mut changed = compact_snapshot();
            changed.view = ViewRef::new(1, 43);
            changed.layout.view = ViewRef::new(1, 43);
            changed
                .layout
                .workspaces
                .retain(|ws| ws.id.as_str() != "read");
            controller.apply_snapshot(changed);
        }
        Scenario::Notifications => {
            seed_notifications(controller, true);
            controller.open_notifications(FocusSource::PanelBell);
        }
        Scenario::NotificationsDnd => {
            seed_notifications(controller, true);
            controller.set_dnd_manual(true);
            controller.open_notifications(FocusSource::PanelBell);
        }
        Scenario::NotificationPrivacy => {
            let base = now();
            controller.notify(notification_input(
                0,
                "files.desktop",
                "文件",
                "复制完成",
                "主窗口的复制任务已完成",
                base,
                0,
            ));
            controller.notify(notification_input(
                0,
                "terminal.desktop",
                "终端",
                "命令结束",
                "退出码 0",
                base + chrono::Duration::seconds(5),
                0,
            ));
            controller.dismiss_all_banners();
            controller.open_notifications(FocusSource::PanelBell);
            let _ = controller.open_notification_privacy();
        }
        Scenario::BannerAndToast => {
            seed_notifications(controller, false);
            controller.push_toast("已复制路径", true);
        }
        Scenario::QuickSettings => {
            controller.open_quick_settings(FocusSource::PanelQuickSettings);
        }
        Scenario::AudioDevices | Scenario::AudioOffline => {
            controller.open_quick_settings(FocusSource::PanelQuickSettings);
            controller.open_audio_devices();
            if scenario == Scenario::AudioDevices {
                controller.audio_state_mut().preselect(
                    AudioDirection::Output,
                    AudioScope::Login,
                    Some(AudioDeviceId::from("usb-headset")),
                );
            }
        }
        Scenario::SharingDetails => {
            controller.open_sharing_details(FocusSource::PanelSharing);
        }
        Scenario::PanelSettings | Scenario::PanelSettingsPartial => {
            if scenario == Scenario::PanelSettingsPartial {
                controller.apply_snapshot(partial_panel_snapshot());
            }
            controller.open_panel_settings(FocusSource::PanelQuickSettings);
            controller.preview_panel_preferences(PanelPreferences {
                edge: PanelEdge::Left,
                thickness: PanelThickness::Thin,
                auto_hide: true,
                scope: PanelScope::PerScreen,
            });
            if scenario == Scenario::PanelSettingsPartial {
                let _ = controller.apply_panel_settings(PanelApplyScope::ThisLogin, None);
            }
        }
        Scenario::SessionMenu => {
            controller.open_session_menu(FocusSource::PanelLaunch);
        }
        Scenario::Calendar => {
            controller.open_calendar(FocusSource::PanelClock);
        }
        Scenario::DesktopMenu => {
            controller.open_desktop_menu(FocusSource::Desktop);
        }
        Scenario::EmptyTrash => {
            controller.open_desktop_menu(FocusSource::Desktop);
            let _ = controller.execute_desktop_menu_action(
                luwe_shell_core::desktop::DesktopMenuAction::EmptyTrash,
            );
        }
        Scenario::Recovery => {
            controller.begin_loading();
        }
        _ => {}
    }

    (theme, scenario == Scenario::Recovery)
}

/// Applies the recovered snapshot for the recovery scenario.
pub fn recover(controller: &mut ShellController) {
    controller.apply_snapshot(ready_snapshot());
}

#[cfg(test)]
mod tests {
    use super::*;
    use luwe_shell_core::launcher;
    use luwe_shell_core::shell::{LauncherPane, Overlay as ShellOverlay};

    fn overlay_kind(controller: &ShellController) -> Option<&'static str> {
        match controller.overlay() {
            None => None,
            Some(ShellOverlay::DesktopMenu) => Some("desktop-menu"),
            Some(ShellOverlay::Launcher(_)) => Some("launcher"),
            Some(ShellOverlay::WorkspaceOverview) => Some("workspaces"),
            Some(ShellOverlay::WindowSwitcher { .. }) => Some("window-switcher"),
            Some(ShellOverlay::TaskGroup { .. }) => Some("task-group"),
            Some(ShellOverlay::TaskOverflow) => Some("task-overflow"),
            Some(ShellOverlay::Notifications) => Some("notifications"),
            Some(ShellOverlay::NotificationPrivacy) => Some("notification-privacy"),
            Some(ShellOverlay::QuickSettings) => Some("quick-settings"),
            Some(ShellOverlay::AudioDevices) => Some("audio-devices"),
            Some(ShellOverlay::SharingDetails) => Some("sharing-details"),
            Some(ShellOverlay::PanelSettings) => Some("panel-settings"),
            Some(ShellOverlay::SessionMenu) => Some("session-menu"),
            Some(ShellOverlay::Calendar) => Some("calendar"),
            Some(ShellOverlay::EmptyTrashConfirm) => Some("empty-trash"),
            Some(ShellOverlay::DesktopNamePrompt { .. }) => Some("desktop-name-prompt"),
        }
    }

    fn expected_overlay(scenario: Scenario) -> Option<&'static str> {
        match scenario {
            Scenario::DesktopMenu => Some("desktop-menu"),
            Scenario::LauncherHome
            | Scenario::LauncherSearch
            | Scenario::LauncherNoMatch
            | Scenario::LauncherAllApps
            | Scenario::LauncherCalculator
            | Scenario::LauncherCalculatorError
            | Scenario::LauncherSettings
            | Scenario::LauncherSettingsUnavailable => Some("launcher"),
            Scenario::Workspaces | Scenario::WorkspacesLost => Some("workspaces"),
            Scenario::WindowSwitcher => Some("window-switcher"),
            Scenario::TaskGroup => Some("task-group"),
            Scenario::TaskOverflow => Some("task-overflow"),
            Scenario::Notifications | Scenario::NotificationsDnd => Some("notifications"),
            Scenario::NotificationPrivacy => Some("notification-privacy"),
            Scenario::QuickSettings => Some("quick-settings"),
            Scenario::AudioDevices | Scenario::AudioOffline => Some("audio-devices"),
            Scenario::SharingDetails => Some("sharing-details"),
            Scenario::PanelSettings | Scenario::PanelSettingsPartial => Some("panel-settings"),
            Scenario::SessionMenu => Some("session-menu"),
            Scenario::Calendar => Some("calendar"),
            Scenario::EmptyTrash => Some("empty-trash"),
            _ => None,
        }
    }

    #[test]
    fn every_scenario_configures_expected_state() {
        for scenario in Scenario::ALL {
            let mut controller = ShellController::new();
            let (theme, recovery) = configure(&mut controller, scenario);

            match scenario {
                Scenario::Loading => {
                    assert_eq!(controller.status(), &ReadStatus::Loading);
                    assert!(!recovery);
                    assert_eq!(theme, ThemeMode::Light);
                    assert_eq!(overlay_kind(&controller), expected_overlay(scenario));
                    continue;
                }
                Scenario::Error => {
                    assert!(matches!(controller.status(), ReadStatus::Error(_)));
                    assert!(!recovery);
                    assert_eq!(overlay_kind(&controller), expected_overlay(scenario));
                    continue;
                }
                Scenario::Recovery => {
                    assert!(recovery);
                    assert_eq!(controller.status(), &ReadStatus::Loading);
                    recover(&mut controller);
                    assert!(controller.is_ready());
                    assert_eq!(overlay_kind(&controller), None);
                    continue;
                }
                _ => assert!(
                    controller.is_ready(),
                    "{} should produce a ready snapshot",
                    scenario.name()
                ),
            }

            assert_eq!(
                overlay_kind(&controller),
                expected_overlay(scenario),
                "{} opened the wrong overlay",
                scenario.name()
            );

            match scenario {
                Scenario::Dark => assert_eq!(theme, ThemeMode::Dark),
                Scenario::HighContrast => assert_eq!(theme, ThemeMode::HighContrast),
                Scenario::ReducedTransparency => {
                    assert!(controller
                        .display()
                        .is_some_and(|display| display.reduce_transparency));
                }
                Scenario::ReducedMotion => {
                    assert!(!controller
                        .display()
                        .is_some_and(|display| display.reduce_transparency));
                }
                Scenario::Empty => {
                    assert!(controller
                        .desktop_snapshot()
                        .is_some_and(|desktop| desktop.directory.items.is_empty()));
                    assert!(controller.task_groups().is_empty());
                    assert!(controller.history().is_empty());
                }
                Scenario::Partial => {
                    assert!(controller
                        .panel_placements()
                        .iter()
                        .any(|placement| !placement.confirmed));
                    assert!(controller
                        .launcher_view()
                        .is_some_and(|view| view.apps.iter().any(|app| !app.launchable)));
                }
                Scenario::LauncherHome => {
                    assert_eq!(controller.launcher_pane(), Some(LauncherPane::Home));
                    assert_eq!(controller.launcher_query(), "");
                }
                Scenario::LauncherSearch => {
                    assert_eq!(controller.launcher_pane(), Some(LauncherPane::Home));
                    assert_eq!(controller.launcher_query(), "终端");
                    assert!(!controller.search_results().is_empty());
                }
                Scenario::LauncherNoMatch => {
                    assert_eq!(controller.launcher_query(), "不存在的应用");
                    assert!(controller.search_results().is_empty());
                }
                Scenario::LauncherAllApps => {
                    assert_eq!(controller.launcher_pane(), Some(LauncherPane::AllApps));
                    assert_eq!(controller.launcher_category(), Some(AppCategory::System));
                    assert!(!controller.category_apps().is_empty());
                }
                Scenario::LauncherCalculator => {
                    assert_eq!(controller.calculator_outcome().value(), Some("14"));
                }
                Scenario::LauncherCalculatorError => {
                    let outcome = controller.calculator_outcome();
                    assert!(outcome.value().is_none());
                    assert!(outcome.message().is_some());
                }
                Scenario::LauncherSettings => {
                    assert!(matches!(
                        controller.settings_search(),
                        Some(launcher::SettingsSearchResult::Matches(rows)) if !rows.is_empty()
                    ));
                }
                Scenario::LauncherSettingsUnavailable => {
                    assert!(matches!(
                        controller.settings_search(),
                        Some(launcher::SettingsSearchResult::Unavailable(_))
                    ));
                }
                Scenario::WindowSwitcher => {
                    assert!(matches!(
                        controller.overlay(),
                        Some(ShellOverlay::WindowSwitcher {
                            from_launcher: true
                        })
                    ));
                    assert!(!controller.window_entries().is_empty());
                }
                Scenario::Workspaces => {
                    assert!(!controller.workspace_entries().is_empty());
                }
                Scenario::WorkspacesLost => {
                    assert!(controller
                        .workspace_entries()
                        .iter()
                        .all(|entry| entry.name != "阅读"));
                }
                Scenario::Notifications => {
                    assert_eq!(controller.history().len(), 2);
                    assert_eq!(controller.unread_count(), 0);
                    assert!(controller.active_banners().is_empty());
                }
                Scenario::NotificationsDnd => {
                    let dnd = controller.dnd_status();
                    assert!(dnd.manual);
                    assert!(dnd.effective);
                }
                Scenario::NotificationPrivacy => {
                    assert_eq!(controller.history().len(), 2);
                }
                Scenario::BannerAndToast => {
                    assert!(!controller.active_banners().is_empty());
                    assert!(controller
                        .active_toasts()
                        .iter()
                        .any(|toast| toast.text == "已复制路径"));
                    assert!(controller.unread_count() > 0);
                }
                Scenario::AudioDevices => {
                    let candidate = controller
                        .audio_state()
                        .route_state(AudioDirection::Output, AudioScope::Login)
                        .and_then(|state| state.candidate.clone());
                    assert_eq!(candidate, Some(AudioDeviceId::from("usb-headset")));
                }
                Scenario::AudioOffline => {
                    assert!(controller.quick_snapshot().is_some_and(|quick| quick
                        .audio
                        .routes
                        .iter()
                        .any(|route| route.offline)));
                }
                Scenario::SharingDetails => {
                    assert!(controller.sharing_summary().is_some());
                }
                Scenario::PanelSettings => {
                    let preview = controller.panel_preview();
                    assert_eq!(preview.edge, PanelEdge::Left);
                    assert_eq!(preview.thickness, PanelThickness::Thin);
                    assert!(preview.auto_hide);
                    assert_eq!(preview.scope, PanelScope::PerScreen);
                    assert!(controller.panel_settings_dirty());
                    assert_eq!(
                        controller.active_panel_preferences().edge,
                        PanelEdge::Bottom
                    );
                }
                Scenario::PanelSettingsPartial => {
                    let results = controller.panel_apply_results();
                    assert!(results.len() >= 2);
                    assert!(results.iter().any(|result| result.applied));
                    assert!(results.iter().any(|result| !result.applied));
                }
                Scenario::SessionMenu => {
                    assert!(!controller.session_actions().is_empty());
                }
                Scenario::DesktopMenu => {
                    assert!(!controller.desktop_menu().is_empty());
                }
                Scenario::EmptyTrash => {
                    assert!(controller.pending_trash().is_some());
                }
                Scenario::TaskbarOverflow => {
                    let layout = controller
                        .taskbar_layout(488.0)
                        .expect("taskbar layout for narrow output");
                    assert!(layout.show_more);
                    assert!(!layout.overflow.is_empty());
                }
                Scenario::TaskbarShared => {
                    assert!(controller.sharing_summary().is_some());
                    assert!(controller.taskbar_layout(488.0).is_some());
                }
                Scenario::TaskOverflow => {
                    let layout = controller
                        .taskbar_layout(488.0)
                        .expect("taskbar layout for narrow output");
                    assert!(layout.show_more);
                }
                _ => {}
            }
        }
    }
}
