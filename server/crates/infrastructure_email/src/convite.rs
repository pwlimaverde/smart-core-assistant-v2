//! O e-mail de convite para a equipe.
//!
//! Mora aqui, e não numa engine de templates, porque é um texto só e o custo de
//! uma engine seria maior que o de escrevê-lo. Quando houver o terceiro
//! e-mail, vale reconsiderar.
//!
//! **Leva um código, não um link.** A web do tenant está fechada na borda
//! (`/v2/tenant` responde 404): o tenant entra só pelo app Windows, que não
//! registra protocolo próprio e não teria como abrir um link. O convidado
//! copia o código e cola no app, em "Tenho um convite" na tela de entrada.

use crate::{EmailError, Enviador};

/// Escapa o que vai para dentro do HTML.
///
/// O nome de quem convida e o nome da empresa vêm do banco, escritos por
/// gente: um `&` num nome de empresa já quebraria a marcação, e um `<script>`
/// faria pior. O corpo em texto puro não precisa disso.
pub(crate) fn escapar(bruto: &str) -> String {
    bruto
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub struct DadosDoConvite<'a> {
    pub para: &'a str,
    /// Nome de quem está sendo convidado.
    pub nome: &'a str,
    pub empresa: &'a str,
    /// Código do convite (o token), para colar no app. Nunca vai para log.
    pub codigo: &'a str,
    pub validade_dias: i64,
}

/// Assunto, texto puro e HTML do convite. Separado do envio para ser testável
/// sem SMTP.
pub(crate) fn montar(dados: &DadosDoConvite<'_>) -> (String, String, String) {
    let DadosDoConvite {
        nome,
        empresa,
        codigo,
        validade_dias,
        ..
    } = *dados;

    let assunto = format!("{empresa} convidou você para o Smart Core Assistant");

    let texto = format!(
        "Olá, {nome}.\n\n\
         {empresa} criou um acesso para você no Smart Core Assistant.\n\n\
         Para entrar, abra o app Smart Core Assistant no seu computador, \
         clique em \"Tenho um convite\" na tela de entrada e informe este \
         código:\n\n\
         {codigo}\n\n\
         O código vale uma vez e expira em {validade_dias} dias. Se ainda não \
         tem o app instalado, peça o instalador a quem convidou você.\n\n\
         Se você não esperava este convite, ignore esta mensagem — sem usar o \
         código, nada acontece.\n"
    );

    // Sem CSS externo nem imagem remota: cliente de e-mail bloqueia os dois por
    // padrão, e o que sobraria seria uma casca. Estilo em atributo `style`, que
    // é o que o Gmail e o Outlook preservam.
    let html = format!(
        r#"<!doctype html>
<html lang="pt-BR"><body style="margin:0;padding:24px;background:#F5F5F4;font-family:system-ui,-apple-system,'Segoe UI',Roboto,sans-serif;color:#1C1917;">
<div style="max-width:520px;margin:0 auto;background:#FFFFFF;border:1px solid #D6D3D1;border-radius:16px;padding:32px;">
  <p style="margin:0 0 24px;font-size:14px;font-weight:600;color:#8B7355;">Smart Core Assistant</p>
  <h1 style="margin:0 0 8px;font-size:20px;line-height:1.3;">Olá, {nome}.</h1>
  <p style="margin:0 0 24px;font-size:15px;line-height:1.6;color:#44403C;">
    {empresa} criou um acesso para você. Abra o app Smart Core Assistant no
    seu computador, clique em <strong>Tenho um convite</strong> na tela de
    entrada e informe o código abaixo.
  </p>
  <p style="margin:0 0 24px;padding:16px;background:#F5F5F4;border-radius:8px;text-align:center;">
    <span style="font-family:ui-monospace,Menlo,monospace;font-size:15px;font-weight:600;word-break:break-all;">{codigo}</span>
  </p>
  <p style="margin:0 0 24px;font-size:13px;color:#78716C;line-height:1.6;">
    Se ainda não tem o app instalado, peça o instalador a quem convidou você.
  </p>
  <p style="margin:0;padding-top:16px;border-top:1px solid #E7E5E4;font-size:12px;color:#78716C;line-height:1.6;">
    O código vale uma vez e expira em {validade_dias} dias. Se você não
    esperava este convite, ignore esta mensagem — sem usar o código, nada
    acontece.
  </p>
</div>
</body></html>"#,
        nome = escapar(nome),
        empresa = escapar(empresa),
        // O código é um token hexadecimal nosso, mas escapar é o hábito certo.
        codigo = escapar(codigo),
        validade_dias = validade_dias,
    );

    (assunto, texto, html)
}

/// Manda o convite. Falha aberta — ver a nota do módulo `lib`.
pub async fn enviar(enviador: &Enviador, dados: DadosDoConvite<'_>) -> Result<(), EmailError> {
    let (assunto, texto, html) = montar(&dados);
    enviador.enviar(dados.para, &assunto, texto, html).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dados<'a>(nome: &'a str, empresa: &'a str) -> DadosDoConvite<'a> {
        DadosDoConvite {
            para: "convidado@exemplo.com",
            nome,
            empresa,
            codigo: "abc123",
            validade_dias: 7,
        }
    }

    /// Nome de empresa com `&` é comum ("Silva & Filhos") e quebraria a
    /// marcação; `<script>` faria pior.
    #[test]
    fn nome_de_terceiro_nao_entra_cru_no_html() {
        let (_, _, html) = montar(&dados("<script>alert(1)</script>", "Silva & Filhos"));
        assert!(html.contains("Silva &amp; Filhos"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!html.contains("<script>"));
    }

    /// A web do tenant está fechada: o e-mail leva o código e o caminho no app,
    /// e nenhum endereço que abriria uma página 404.
    #[test]
    fn leva_o_codigo_e_nenhum_link() {
        let (_, texto, html) = montar(&dados("Maria", "Empresa"));
        for corpo in [&texto, &html] {
            assert!(corpo.contains("abc123"), "o código precisa estar no corpo");
            assert!(corpo.contains("Tenho um convite"));
            assert!(!corpo.contains("/v2/tenant"));
            assert!(!corpo.contains("aceitar-convite"));
            assert!(!corpo.contains("href="));
        }
    }

    /// Sem SMTP configurado o envio não é erro — ver a nota do módulo `lib`.
    #[tokio::test]
    async fn desligado_nao_falha() {
        let r = enviar(&Enviador::Desligado, dados("Maria", "Empresa")).await;
        assert!(r.is_ok());
    }

    #[test]
    fn escape_preserva_texto_normal() {
        assert_eq!(escapar("Maria de Souza"), "Maria de Souza");
    }
}
