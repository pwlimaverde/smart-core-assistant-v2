//! O e-mail de redefinição de senha (N11 E8).
//!
//! **Leva um código, não um link** — mesmo motivo do convite (ver
//! `convite.rs`): a web do tenant está fechada na borda e o app Windows não
//! abre links. A pessoa cola o código na tela de entrada, em "Esqueci minha
//! senha" → "Já tenho um código". O painel do superusuário (web) usa a mesma
//! tela, por isso o texto fala em "tela de entrada", e não em app Windows.

use crate::{convite::escapar, EmailError, Enviador};

pub struct DadosDaRedefinicao<'a> {
    pub para: &'a str,
    /// Como a pessoa é chamada no e-mail; vazio vira um "Olá." sem nome.
    pub nome: &'a str,
    /// Código de redefinição (o token). Nunca vai para log.
    pub codigo: &'a str,
    pub validade_min: i64,
}

/// Assunto, texto puro e HTML. Separado do envio para ser testável sem SMTP.
pub(crate) fn montar(dados: &DadosDaRedefinicao<'_>) -> (String, String, String) {
    let DadosDaRedefinicao {
        nome,
        codigo,
        validade_min,
        ..
    } = *dados;

    let saudacao = if nome.trim().is_empty() {
        "Olá.".to_string()
    } else {
        format!("Olá, {nome}.")
    };
    let assunto = "Redefinição de senha do Smart Core Assistant".to_string();

    // A última frase importa mais que a primeira: quem recebe isto sem ter
    // pedido precisa saber, sem fazer nada, que a senha dele continua a mesma.
    let texto = format!(
        "{saudacao}\n\n\
         Recebemos um pedido para redefinir a senha da sua conta no Smart Core \
         Assistant.\n\n\
         Para escolher uma senha nova, na tela de entrada do Smart Core \
         Assistant clique em \"Esqueci minha senha\" e depois em \"Já tenho \
         um código\", e informe este código:\n\n\
         {codigo}\n\n\
         O código vale uma vez e expira em {validade_min} minutos. Ao trocar a \
         senha, as sessões abertas em outros aparelhos são encerradas.\n\n\
         Se não foi você, ignore esta mensagem — sua senha continua a mesma.\n"
    );

    let html = format!(
        r#"<!doctype html>
<html lang="pt-BR"><body style="margin:0;padding:24px;background:#F5F5F4;font-family:system-ui,-apple-system,'Segoe UI',Roboto,sans-serif;color:#1C1917;">
<div style="max-width:520px;margin:0 auto;background:#FFFFFF;border:1px solid #D6D3D1;border-radius:16px;padding:32px;">
  <p style="margin:0 0 24px;font-size:14px;font-weight:600;color:#8B7355;">Smart Core Assistant</p>
  <h1 style="margin:0 0 8px;font-size:20px;line-height:1.3;">{saudacao}</h1>
  <p style="margin:0 0 24px;font-size:15px;line-height:1.6;color:#44403C;">
    Recebemos um pedido para redefinir a senha da sua conta. Na tela de
    entrada do Smart Core Assistant, clique em <strong>Esqueci minha senha</strong> e depois em
    <strong>Já tenho um código</strong>, e informe o código abaixo.
  </p>
  <p style="margin:0 0 24px;padding:16px;background:#F5F5F4;border-radius:8px;text-align:center;">
    <span style="font-family:ui-monospace,Menlo,monospace;font-size:15px;font-weight:600;word-break:break-all;">{codigo}</span>
  </p>
  <p style="margin:0;padding-top:16px;border-top:1px solid #E7E5E4;font-size:12px;color:#78716C;line-height:1.6;">
    O código vale uma vez e expira em {validade_min} minutos. Ao trocar a senha,
    as sessões abertas em outros aparelhos são encerradas. Se não foi você,
    ignore esta mensagem — sua senha continua a mesma.
  </p>
</div>
</body></html>"#,
        saudacao = escapar(&saudacao),
        codigo = escapar(codigo),
        validade_min = validade_min,
    );

    (assunto, texto, html)
}

/// Manda o código de redefinição. Falha aberta — ver a nota do módulo `lib`.
pub async fn enviar(enviador: &Enviador, dados: DadosDaRedefinicao<'_>) -> Result<(), EmailError> {
    let (assunto, texto, html) = montar(&dados);
    enviador.enviar(dados.para, &assunto, texto, html).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dados() -> DadosDaRedefinicao<'static> {
        DadosDaRedefinicao {
            para: "maria@exemplo.com",
            nome: "Maria",
            codigo: "abc123",
            validade_min: 60,
        }
    }

    /// Sem SMTP configurado o envio não é erro — ver a nota do módulo `lib`.
    #[tokio::test]
    async fn desligado_nao_falha() {
        let r = enviar(&Enviador::Desligado, dados()).await;
        assert!(r.is_ok());
    }

    /// O e-mail leva o código e o caminho no app; nenhum endereço da web do
    /// tenant, que responde 404.
    #[test]
    fn leva_o_codigo_e_nenhum_link() {
        let (_, texto, html) = montar(&dados());
        for corpo in [&texto, &html] {
            assert!(corpo.contains("abc123"));
            assert!(corpo.contains("Já tenho um código"));
            assert!(!corpo.contains("redefinir-senha"));
            assert!(!corpo.contains("href="));
        }
    }
}
