//! Browser keybindings (from `actions.rs`). GPUI's fourteen action structs
//! become one [`BrowserAction`] enum dispatched through a zgx [`Keymap`].

use zgx::{
    actions::{Action, KeyBinding, Keymap, Keystroke},
    input::{Key, Modifiers},
};

pub const BROWSER_KEY_CONTEXT: &str = "Browser";
pub const BROWSER_ADDRESS_KEY_CONTEXT: &str = "BrowserAddress";

// Actions (from `actions.rs`, one enum instead of fourteen structs)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserAction {
    Back,
    Forward,
    Reload,
    HardReload,
    Stop,
    Devtools,
    ToggleInspect,
    FocusAddress,
    AddressSubmit,
    AddressCancel,
    AddressUp,
    AddressDown,
}

pub fn browser_keymap() -> Keymap {
    let meta = if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Modifiers::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    };
    let stroke = |character: &str, modifiers: Modifiers| {
        Keystroke::new(Key::Character(character.to_owned()), modifiers)
    };
    let bind = |map: Keymap, keys: &[(&str, Modifiers)], action: BrowserAction| {
        let mut map = map;
        for (key, modifiers) in keys {
            map = map.bind(
                KeyBinding::new([stroke(key, *modifiers)], Action::new(action))
                    .expect("valid browser keybinding"),
            );
        }
        map
    };

    let map = Keymap::new().context(BROWSER_KEY_CONTEXT);
    let map = bind(map, &[("[", meta)], BrowserAction::Back);
    let map = bind(map, &[("]", meta)], BrowserAction::Forward);
    let map = bind(map, &[("r", meta)], BrowserAction::Reload);
    let map = bind(
        map,
        &[(
            "r",
            Modifiers {
                shift: true,
                ..meta
            },
        )],
        BrowserAction::HardReload,
    );
    let map = bind(
        map,
        &[(
            "i",
            Modifiers {
                shift: true,
                ..meta
            },
        )],
        BrowserAction::Devtools,
    );
    let map = bind(
        map,
        &[(
            "c",
            Modifiers {
                shift: true,
                ..meta
            },
        )],
        BrowserAction::ToggleInspect,
    );
    let map = bind(map, &[("l", meta)], BrowserAction::FocusAddress);
    map.context(BROWSER_ADDRESS_KEY_CONTEXT)
        .bind(
            KeyBinding::new([Keystroke::new(Key::Enter, Modifiers::default())], {
                Action::new(BrowserAction::AddressSubmit)
            })
            .expect("valid address keybinding"),
        )
        .bind(
            KeyBinding::new(
                [Keystroke::new(Key::Escape, Modifiers::default())],
                Action::new(BrowserAction::AddressCancel),
            )
            .expect("valid address keybinding"),
        )
        .bind(
            KeyBinding::new(
                [Keystroke::new(Key::ArrowUp, Modifiers::default())],
                Action::new(BrowserAction::AddressUp),
            )
            .expect("valid address keybinding"),
        )
        .bind(
            KeyBinding::new(
                [Keystroke::new(Key::ArrowDown, Modifiers::default())],
                Action::new(BrowserAction::AddressDown),
            )
            .expect("valid address keybinding"),
        )
}
