//! Central registry of global keyboard shortcuts.
//!
//! Every window-wide shortcut lives here: the actions are defined in this one
//! module, their keystrokes are bound once in [`init`], and their handlers are
//! registered once in [`init_handlers`].
//!
//! Bindings are scoped by key context: they fire anywhere in the window that
//! a deeper context (composer, menus, palette) has not claimed the same
//! keystroke for itself. On Linux/Windows `secondary` is Ctrl, so those
//! bindings use a `!Terminal` predicate (parsed by `key_binding`) to leave
//! shell keystrokes alone while the terminal is focused.

use gpui::{App, KeyBinding, actions};

#[cfg(not(target_os = "macos"))]
const OUTSIDE_TERMINAL: Option<&str> = Some("!Terminal");
#[cfg(target_os = "macos")]
const OUTSIDE_TERMINAL: Option<&str> = None;

actions!(
    console_global,
    [
        /// Open a new desktop window (cmd-shift-n).
        NewWindow,
        /// Close the active workspace tab.
        CloseTab,
        /// Create a chat session in the active pane.
        NewChat,
        /// Toggle the settled mark on the chat the user is looking at: file
        /// it away, or bring a settled chat back to active (cmd-shift-s).
        SettleSession,
        /// Toggle the pinned mark on the chat the user is looking at (cmd-shift-p).
        PinSession,
        /// Delete the chat the user is looking at (cmd-shift-d).
        DeleteSession,
        /// Open a new terminal tab in the active pane (cmd-shift-t).
        NewTerminal,
        /// Open a new browser tab in the active pane (cmd-shift-b).
        NewBrowser,
        /// Open the project directory browser palette to add a project (cmd-o).
        AddProject,
        /// Open the New Project dialog (blank or clone from GitHub). Menu-only
        /// on purpose: it has no default shortcut because "add project" and
        /// "new project" are different jobs and one keystroke should not be
        /// ambiguous between them.
        NewProject,
        /// Open the quick file search palette scoped to the active pane's project (cmd-p).
        QuickOpenFile,
        /// Focus the sidebar session search input (cmd-f).
        FocusSidebarSearch,
        /// Toggle the command palette.
        ToggleCommandPalette,
        /// Toggle the open-tab palette (browser tabs first, then terminals,
        /// then chat tabs sorted by recently-updated).
        ToggleTabPalette,
        /// Open the global content search panel scoped to the active pane's
        /// project root (cmd-shift-f).
        ToggleGlobalSearch,
        /// Move keyboard focus to the active pane's composer.
        FocusComposer,
        /// Toggle the active pane's model picker (cmd-/).
        ToggleModelPicker,
        /// Toggle the active pane's thinking mode selector (cmd-.).
        ToggleThinkingPicker,
        /// Move keyboard focus into the open picker's search field (/).
        /// Scoped to the open-menu key context, so it only fires while a
        /// menu/popover card is open.
        FocusModelSearch,
        /// Cycle the active pane's approval mode (shift-tab). Scoped to the
        /// composer's key context so Shift+Tab keeps its focus meaning
        /// everywhere else.
        CycleApprovalMode,
        /// Open settings window.
        OpenSettings,
        CheckForUpdates,
        /// Toggle the left sidebar.
        ToggleLeftSidebar,
        /// Jump to the nth visible sidebar session (browser-tab style).
        SwitchSession1,
        SwitchSession2,
        SwitchSession3,
        SwitchSession4,
        SwitchSession5,
        SwitchSession6,
        SwitchSession7,
        SwitchSession8,
        SwitchSession9,
        /// Jump to the nth tab of the active workspace pane, any tab type
        /// (Option+1–9 / Alt+1–9).
        SwitchWorkspaceTab1,
        SwitchWorkspaceTab2,
        SwitchWorkspaceTab3,
        SwitchWorkspaceTab4,
        SwitchWorkspaceTab5,
        SwitchWorkspaceTab6,
        SwitchWorkspaceTab7,
        SwitchWorkspaceTab8,
        SwitchWorkspaceTab9,
    ]
);

/// Register the global shortcuts. Called once at startup, after the more
/// specific context bindings, so those keep winning ties inside their own
/// contexts.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        // `secondary` is cmd on macOS and ctrl on Linux/Windows.
        // Two spellings cover NewWindow: GPUI matches the key letter
        // case-sensitively, and macOS reports an uppercase "N" while
        // Shift is held. (No separate cmd-* bindings — "cmd" parses to
        // the same platform modifier as "secondary".)
        // Shift-modified Cmd/Ctrl combinations have no standard shell meaning,
        // so window/tab creation stays available from inside a terminal.
        console_ui::key_binding("secondary-shift-n", NewWindow, None, cx),
        console_ui::key_binding("secondary-shift-N", NewWindow, None, cx),
        console_ui::key_binding("secondary-shift-t", NewTerminal, None, cx),
        console_ui::key_binding("secondary-shift-T", NewTerminal, None, cx),
        // Browser tabs are deferred on Windows.
        #[cfg(not(target_os = "windows"))]
        console_ui::key_binding("secondary-shift-b", NewBrowser, OUTSIDE_TERMINAL, cx),
        #[cfg(not(target_os = "windows"))]
        console_ui::key_binding("secondary-shift-B", NewBrowser, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-w", CloseTab, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-n", NewChat, OUTSIDE_TERMINAL, cx),
        // ⇧⌘S files the chat away. Both letter spellings are bound for the
        // reason spelled out above: macOS reports an uppercase "S" while
        // Shift is held.
        console_ui::key_binding("secondary-shift-s", SettleSession, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-shift-S", SettleSession, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-shift-p", PinSession, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-shift-P", PinSession, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-shift-d", DeleteSession, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-shift-D", DeleteSession, OUTSIDE_TERMINAL, cx),
        // cmd-o / cmd-p — same as Zed; our File menu owns the key equivalents
        // so AppKit routes them to us instead of the system Open/Print handlers.
        console_ui::key_binding("secondary-o", AddProject, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-p", QuickOpenFile, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-f", FocusSidebarSearch, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-k", ToggleCommandPalette, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-t", ToggleTabPalette, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding(
            "secondary-shift-f",
            ToggleGlobalSearch,
            OUTSIDE_TERMINAL,
            cx,
        ),
        console_ui::key_binding(
            "secondary-shift-F",
            ToggleGlobalSearch,
            OUTSIDE_TERMINAL,
            cx,
        ),
        console_ui::key_binding("secondary-l", FocusComposer, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-/", ToggleModelPicker, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-.", ToggleThinkingPicker, OUTSIDE_TERMINAL, cx),
        // Plain `/` refocuses the open picker's search box. Scoped to the
        // menu context so it can only fire while a menu/popover card is
        // open — everywhere else `/` types normally. `ConsoleMenu` matches
        // at any depth, so this also fires when the search field itself
        // holds focus (`ConsoleMenu > ComposerInput`); the handler checks
        // focus and inserts a literal `/` in that case.
        KeyBinding::new("/", FocusModelSearch, Some(console_ui::MENU_CONTEXT)),
        // Shift+Tab cycles approval mode, but only while the composer holds
        // focus — elsewhere Shift+Tab is focus-previous as usual.
        KeyBinding::new("shift-tab", CycleApprovalMode, Some("ComposerInput")),
        console_ui::key_binding("secondary-,", OpenSettings, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-b", ToggleLeftSidebar, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-1", SwitchSession1, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-2", SwitchSession2, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-3", SwitchSession3, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-4", SwitchSession4, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-5", SwitchSession5, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-6", SwitchSession6, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-7", SwitchSession7, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-8", SwitchSession8, OUTSIDE_TERMINAL, cx),
        console_ui::key_binding("secondary-9", SwitchSession9, OUTSIDE_TERMINAL, cx),
        // Option+1–9 (Alt elsewhere): switch tabs within the active workspace
        // pane. The terminal owns these keystrokes for its shell, so they
        // use the same negated context predicate on every OS.
        KeyBinding::new("alt-1", SwitchWorkspaceTab1, Some("!Terminal")),
        KeyBinding::new("alt-2", SwitchWorkspaceTab2, Some("!Terminal")),
        KeyBinding::new("alt-3", SwitchWorkspaceTab3, Some("!Terminal")),
        KeyBinding::new("alt-4", SwitchWorkspaceTab4, Some("!Terminal")),
        KeyBinding::new("alt-5", SwitchWorkspaceTab5, Some("!Terminal")),
        KeyBinding::new("alt-6", SwitchWorkspaceTab6, Some("!Terminal")),
        KeyBinding::new("alt-7", SwitchWorkspaceTab7, Some("!Terminal")),
        KeyBinding::new("alt-8", SwitchWorkspaceTab8, Some("!Terminal")),
        KeyBinding::new("alt-9", SwitchWorkspaceTab9, Some("!Terminal")),
    ]);
}

/// Register the app-global handlers for the actions bound in [`init`].
///
/// These handlers dynamically route to the active/focused window so multi-window
/// setups dispatch shortcuts to whichever window the user is currently working in.
pub fn init_handlers(cx: &mut App) {
    cx.on_action(|_: &NewWindow, cx| {
        crate::window::open_workspace_window(cx, crate::window::WindowLaunchTarget::Fresh);
    });

    cx.on_action(|_: &CloseTab, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.close_tab(cx));
        }
    });

    cx.on_action(|_: &NewChat, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.open_floating_composer(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &NewTerminal, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.open_terminal_tab(window, cx));
                    })
                    .ok();
            });
        }
    });

    // Browser tabs are deferred on Windows.
    #[cfg(not(target_os = "windows"))]
    cx.on_action(|_: &NewBrowser, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.open_browser_tab(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &SettleSession, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.toggle_settle_selected_session(cx));
        }
    });

    cx.on_action(|_: &PinSession, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.toggle_pin_selected_session(cx));
        }
    });

    cx.on_action(|_: &DeleteSession, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| {
                            this.delete_selected_session(window, cx);
                        });
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &OpenSettings, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.open_settings(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &CheckForUpdates, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| {
                            this.open_settings_tab(
                                console_ui::settings::SettingsTab::Updates,
                                window,
                                cx,
                            );
                            this.check_for_update(cx);
                        });
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &FocusSidebarSearch, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.start_sidebar_search(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &ToggleCommandPalette, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.toggle_command_palette(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &ToggleTabPalette, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.toggle_tab_palette(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &ToggleGlobalSearch, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.toggle_global_search(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &AddProject, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.open_project_browse(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &NewProject, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.open_new_project_dialog(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &QuickOpenFile, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.open_quick_open(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &FocusComposer, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.focus_composer(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &ToggleModelPicker, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.toggle_model_picker(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &ToggleThinkingPicker, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.toggle_thinking_picker(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &FocusModelSearch, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.focus_model_search(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &CycleApprovalMode, cx| {
        if let Some((window, app)) = crate::window::get_active_window(cx) {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        app.update(cx, |this, cx| this.cycle_approval_mode(window, cx));
                    })
                    .ok();
            });
        }
    });

    cx.on_action(|_: &ToggleLeftSidebar, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.toggle_left_sidebar(cx));
        }
    });

    cx.on_action(|_: &SwitchSession1, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(0, cx));
        }
    });

    cx.on_action(|_: &SwitchSession2, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(1, cx));
        }
    });

    cx.on_action(|_: &SwitchSession3, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(2, cx));
        }
    });

    cx.on_action(|_: &SwitchSession4, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(3, cx));
        }
    });

    cx.on_action(|_: &SwitchSession5, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(4, cx));
        }
    });

    cx.on_action(|_: &SwitchSession6, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(5, cx));
        }
    });

    cx.on_action(|_: &SwitchSession7, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(6, cx));
        }
    });

    cx.on_action(|_: &SwitchSession8, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(7, cx));
        }
    });

    cx.on_action(|_: &SwitchSession9, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_session_by_visible_index(8, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab1, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(0, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab2, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(1, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab3, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(2, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab4, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(3, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab5, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(4, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab6, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(5, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab7, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(6, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab8, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(7, cx));
        }
    });

    cx.on_action(|_: &SwitchWorkspaceTab9, cx| {
        if let Some((_, app)) = crate::window::get_active_window(cx) {
            app.update(cx, |this, cx| this.select_workspace_tab_by_index(8, cx));
        }
    });
}

/// Normalize a live keystroke into the canonical shortcut form
/// (`console_core::canonicalize_shortcut`): modifiers in ctrl-alt-cmd-shift
/// order, lowercase key. The platform (Cmd/Super/Win) modifier counts as
/// `cmd`, matching what `console.toml` authors write on every OS.
///
/// Project script dispatch does not use keymap bindings — script ids are
/// dynamic — so the main window's root key handler compares against this
/// form instead. Only keystrokes that matched no binding and were consumed
/// by no focused element ever reach that handler, which is what keeps
/// composer, terminal, browser, and palette shortcuts intact.
pub fn normalize_script_keystroke(keystroke: &gpui::Keystroke) -> Option<String> {
    let mut raw = String::new();
    let modifiers = &keystroke.modifiers;
    // Extraction order is irrelevant: canonicalization reorders.
    if modifiers.control {
        raw.push_str("ctrl-");
    }
    if modifiers.alt {
        raw.push_str("alt-");
    }
    if modifiers.platform {
        raw.push_str("cmd-");
    }
    if modifiers.shift {
        raw.push_str("shift-");
    }
    raw.push_str(&keystroke.key);
    console_core::canonicalize_shortcut(&raw)
}
