// Build grátis: os clientes não ficam mudos em segundo plano. Sobram só os
// ganchos que a olhada de cada segundo e o fechar chamam, sem fazer nada.

/// A opção de silenciar os clientes em segundo plano não existe nesta edição.
pub(crate) fn mute_background_enabled(_settings: &SettingsStore) -> bool {
    false
}

/// A parte de áudio da olhada de cada segundo (`focus_follow_tick`).
fn live_audio_tick(_enabled: bool, _ours: &std::collections::HashSet<u32>, _active: Option<u32>) {}

/// Chamado antes de fechar um processo.
pub(crate) fn live_audio_before_close(_pid: u32) {}

/// Ao fechar o app.
pub fn release_live_audio() -> usize {
    0
}
