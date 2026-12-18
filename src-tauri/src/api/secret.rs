//! Comparação de senha do servidor web local.

/// `expected == sent` em tempo que não depende de onde os dois diferem: só o
/// tamanho pode vazar, nunca o conteúdo (auditoria A-05, `fe3b5cac`).
pub fn password_matches(expected: &str, sent: &str) -> bool {
    let (expected, sent) = (expected.as_bytes(), sent.as_bytes());
    if expected.len() != sent.len() {
        return false;
    }
    let diff = expected.iter().zip(sent).fold(0u8, |acc, (a, b)| acc | (a ^ b));
    std::hint::black_box(diff) == 0
}
