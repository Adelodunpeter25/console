pub mod attachment;
pub mod autocomplete;
pub mod chat_loading_skeleton;
pub mod composer_pills;
pub mod composer_view;
pub mod copy_button;
pub mod error_banner;
pub mod file_browser;
pub mod file_mention_chip;
pub mod floating_composer;
pub mod github_menu;
pub mod global_search_panel;
pub(crate) mod image_hover;
pub mod image_viewer;
pub mod input;
pub mod mic_button;
pub mod model_picker;
pub mod notice_banner;
pub mod palette;
pub mod picker_menus;
pub(crate) mod pill_popovers;
pub mod project_browse_palette;
pub mod queued_prompt_card;
pub mod quick_open_palette;
pub mod server_selector;
pub mod stripe;
pub(crate) mod text_hover;
pub mod usage_meter;
pub mod usage_panel;
pub mod workspace_footer;

pub use attachment::{attachment_dimensions, attachment_image};
pub use autocomplete::{
    AUTOCOMPLETE_CONTEXT, AutocompleteConfirm, AutocompleteContentKey, AutocompleteDismiss,
    AutocompleteItem, AutocompleteKind, AutocompleteNext, AutocompletePlacement,
    AutocompletePrevious, AutocompleteTrigger, AutocompleteView, detect_trigger, filter_items,
    init as init_autocomplete_keybindings, slugify_chat_title,
};
pub use chat_loading_skeleton::chat_loading_skeleton;
pub use composer_pills::{
    AutomationsPill, PullRequestChip, ShellEntry, ShellsPill, SubagentsPill, SuggestionItem,
    SuggestionsPill, composer_pills,
};
pub(crate) use composer_view::plan_mode_stripes;
pub use composer_view::{ComposerAnnotation, ComposerComment, ComposerView};
pub use copy_button::{copy_button, copy_button_with_action};
pub use error_banner::{BannerAction, error_banner};
pub use file_browser::FileBrowser;
pub use file_mention_chip::{
    FILE_MENTION_ICON_SIZE, FILE_MENTION_RADIUS, file_mention_chip, file_mention_colors,
};
pub(crate) use file_mention_chip::{InlineFileMention, InlineFileMentionText};
/// The card's Escape binding, registered at app init alongside every other
/// surface's keys.
pub use floating_composer::init as init_floating_composer_keybindings;
pub use floating_composer::{
    BranchChoice, FloatingComposerData, FloatingComposerState, FloatingComposerView,
    FloatingSnapshot, FloatingSubmit, PendingFile, PendingPaste, resolve_pending_files,
    resolve_pending_pastes,
};
pub use github_menu::github_menu_section;
pub use global_search_panel::GlobalSearchPanel;
pub use image_viewer::{ImageViewer, ImageViewerModal, ImageViewerState, fit_scale, image_bounds};
pub use input::*;
pub use model_picker::{
    ModelDropdownMenu, ModelRolePicker, PickerTab, format_model_name,
    init_model_picker_keybindings, provider_svg_path,
};
pub use notice_banner::notice_banner;
pub use palette::{CommandPalette, CommandPaletteModal, PaletteEntry, init_palette_keybindings};
pub use picker_menus::{
    BranchModeRow, ProjectMenuExtras, branch_menu_section, project_menu_section,
};
pub use project_browse_palette::ProjectBrowsePalette;
pub use queued_prompt_card::{queued_prompt_card, queued_prompt_row, queued_prompts_stack};
pub use quick_open_palette::QuickOpenPalette;
pub use server_selector::server_selector;
pub use stripe::centered_stripe;
pub use usage_meter::UsageMeter;
pub use usage_panel::UsagePanel;
pub use workspace_footer::WorkspaceFooter;
