// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
use crate::ui::settings::*;

impl SettingsView {
    /// Dedicated AI Accounts settings page: consolidates Cursor PKCE sign-in, CLI auth,
    /// DPAPI API keys, and connection tests for every AI provider in one place.
    pub(crate) fn render_ai_accounts(
        &self,
        t: &UiTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        widgets::telemetry::AI_PROVIDERS
            .iter()
            .map(|meta| {
                let rows = self.render_ai_provider_account_rows(meta.id, t, window, cx);
                section_card(t, meta.name.to_owned(), rows).into_any_element()
            })
            .collect()
    }
}
