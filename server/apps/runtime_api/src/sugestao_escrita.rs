//! Plano 46 — as portas da sugestão de escrita ligadas ao `data_redis` e ao
//! `ia_engine`. A regra (cache, vaga, limites) mora em
//! `application::sugestao_escrita`; nada aqui loga o texto.

use std::time::Duration;

use application::auth::login::{montar_envelope_request, AuthDeps};
use application::sugestao_escrita::{IaIndisponivel, LimiteDeSugestao, Redator, RespostaDaIa};
use async_trait::async_trait;
use contracts::MessageKind;
use ia_client::client::{IaEngineError, SugerirEscritaInput};
use uuid::Uuid;

/// Curto: sem o contador não há sugestão, e quem digita não espera por ela.
const PRAZO_REDIS: Duration = Duration::from_secs(1);

pub(crate) struct LimiteRpc<'a> {
    pub deps: &'a AuthDeps,
    pub traceparent: &'a str,
}

#[async_trait]
impl LimiteDeSugestao for LimiteRpc<'_> {
    async fn tentativa(&self, recurso: &str, id: &str, janela_s: u64) -> Option<u64> {
        let req = montar_envelope_request(
            Uuid::nil(),
            self.traceparent,
            "RegisterRateLimitAttempt",
            &serde_json::json!({ "recurso": recurso, "id": id, "window_s": janela_s }),
        );
        let resp = self.deps.redis.call(req, PRAZO_REDIS).await.ok()?;
        if resp.kind == MessageKind::Error as i32 {
            return None;
        }
        serde_json::from_slice::<serde_json::Value>(&resp.payload)
            .ok()?
            .get("attempts")?
            .as_u64()
    }
}

/// Sempre o `ia_engine`: o motor Jev decide, não redige.
pub(crate) struct RedatorIa<'a> {
    pub ia: &'a dyn ia_client::IaEngineClient,
    pub traceparent: &'a str,
}

#[async_trait]
impl Redator for RedatorIa<'_> {
    async fn sugerir(&self, tenant_id: Uuid, texto: &str) -> Result<RespostaDaIa, IaIndisponivel> {
        let pedido = SugerirEscritaInput {
            tenant_id: tenant_id.to_string(),
            texto: texto.to_string(),
        };
        match self.ia.sugerir_escrita(pedido, self.traceparent).await {
            Ok(r) if r.descartada => Ok(RespostaDaIa::Descartada),
            Ok(r) if r.mudou && !r.sugestao.is_empty() => {
                Ok(RespostaDaIa::Sugerida(r.sugestao.into()))
            }
            Ok(_) => Ok(RespostaDaIa::SemMudanca),
            Err(e) => {
                // Só o tipo: a mensagem vem de fora e poderia ecoar o texto.
                let motivo = match e {
                    IaEngineError::Timeout => "timeout",
                    IaEngineError::Unavailable(_) => "indisponivel",
                    IaEngineError::Invalid(_) => "invalido",
                    IaEngineError::Internal(_) => "interno",
                };
                tracing::warn!(
                    error_code = "SUGESTAO_IA_FALHOU",
                    motivo,
                    "a IA não devolveu a sugestão de escrita"
                );
                Err(IaIndisponivel)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ia_client::client::SugerirEscritaOutput;
    use ia_client::MockIaEngineClient;

    async fn pedir(
        resposta: Result<SugerirEscritaOutput, IaEngineError>,
    ) -> Result<RespostaDaIa, IaIndisponivel> {
        let mut ia = MockIaEngineClient::new();
        ia.expect_sugerir_escrita()
            .times(1)
            .withf(|r, _| r.texto == "texto" && r.tenant_id == Uuid::nil().to_string())
            .return_once(move |_, _| resposta);
        let redator = RedatorIa {
            ia: &ia,
            traceparent: "",
        };
        redator.sugerir(Uuid::nil(), "texto").await
    }

    fn saida(sugestao: &str, mudou: bool, descartada: bool) -> SugerirEscritaOutput {
        SugerirEscritaOutput {
            sugestao: sugestao.into(),
            mudou,
            descartada,
        }
    }

    #[tokio::test]
    async fn traduz_cada_resposta_do_ia_engine() {
        for (resposta, esperado) in [
            (
                Ok(saida("Texto.", true, false)),
                Ok(RespostaDaIa::Sugerida("Texto.".into())),
            ),
            (Ok(saida("", false, false)), Ok(RespostaDaIa::SemMudanca)),
            (Ok(saida("", false, true)), Ok(RespostaDaIa::Descartada)),
            // `mudou` sem texto é defeito: nunca vira uma sugestão vazia.
            (Ok(saida("", true, false)), Ok(RespostaDaIa::SemMudanca)),
            (Err(IaEngineError::Timeout), Err(IaIndisponivel)),
            (
                Err(IaEngineError::Internal("eco".into())),
                Err(IaIndisponivel),
            ),
        ] {
            assert_eq!(pedir(resposta).await, esperado);
        }
    }
}
