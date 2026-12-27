//! RPCs da reanálise de mídia, usadas só pelo scheduler do worker: reservar o
//! próximo lote e registrar o desfecho de cada tentativa.
//!
//! `analise` e `resumo` são conteúdo do cliente: nunca entram em log ou span.

use contracts::Envelope;
use infrastructure_postgres::atendimentos::reanalise_midia::ResultadoReanalise;
use transport::Server;

use crate::{contexto_do_envelope, erro, id_do_payload, ok_reply, ports, AppState};

/// Teto do lote, seja qual for o pedido: cada mídia custa uma chamada paga, e o
/// lote inteiro precisa caber na reserva de 20 minutos.
const LIMITE_MAXIMO: i64 = 6;

/// Teto do adiamento (uma semana), para um valor errado não tirar a mídia da fila.
const ADIAMENTO_MAXIMO_MIN: i64 = 7 * 24 * 60;

fn payload_de(env: &Envelope) -> serde_json::Value {
    serde_json::from_slice(&env.payload).unwrap_or_default()
}

fn tipos_do_payload(p: &serde_json::Value) -> Vec<String> {
    p.get("tipos")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

async fn handler_reservar(store: &dyn ports::AtendimentoStore, env: Envelope) -> Envelope {
    let p = payload_de(&env);
    let limite = p.get("limite").and_then(|v| v.as_i64()).unwrap_or(5);
    let idade_max_dias = p
        .get("idade_max_dias")
        .and_then(|v| v.as_i64())
        .and_then(|d| i32::try_from(d).ok())
        .unwrap_or(30);
    let tipos = tipos_do_payload(&p);
    let ctx = contexto_do_envelope(&env);
    match store
        .reservar_midias_sem_analise(
            &ctx,
            limite.clamp(1, LIMITE_MAXIMO),
            tipos,
            idade_max_dias.max(1),
        )
        .await
    {
        Ok(midias) => ok_reply(
            &env,
            "ReservarMidiasSemAnaliseReply",
            serde_json::json!({ "midias": midias }),
        ),
        Err(e) => erro(e.into(), &env),
    }
}

/// O desfecho pedido, ou `None` quando o payload não diz qual foi.
fn resultado_do_payload(p: &serde_json::Value) -> Option<ResultadoReanalise> {
    let texto = |chave: &str| {
        p.get(chave)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or_default()
            .to_string()
    };
    match p.get("resultado").and_then(|v| v.as_str())? {
        "analisada" => Some(texto("analise"))
            .filter(|a| !a.is_empty())
            .map(|analise| ResultadoReanalise::Analisada {
                analise,
                resumo: texto("resumo"),
            }),
        "falhou" => Some(ResultadoReanalise::Falhou {
            motivo: texto("motivo"),
            definitiva: p
                .get("definitiva")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        }),
        "adiada" => {
            let minutos = p.get("minutos").and_then(|v| v.as_i64())?;
            Some(ResultadoReanalise::Adiada {
                motivo: texto("motivo"),
                minutos: minutos.clamp(1, ADIAMENTO_MAXIMO_MIN) as i32,
                tipos: tipos_do_payload(p),
            })
        }
        _ => None,
    }
}

async fn handler_registrar(store: &dyn ports::AtendimentoStore, env: Envelope) -> Envelope {
    let p = payload_de(&env);
    let (Some(mensagem_id), Some(resultado)) =
        (id_do_payload(&p, "mensagem_id"), resultado_do_payload(&p))
    else {
        return erro(
            error_core::AppError::Validation("mensagem ou desfecho da reanálise ausente".into()),
            &env,
        );
    };
    let ctx = contexto_do_envelope(&env);
    match store
        .registrar_reanalise_midia(&ctx, mensagem_id, resultado)
        .await
    {
        Ok(estado) => ok_reply(
            &env,
            "RegistrarReanaliseMidiaReply",
            serde_json::json!({ "estado": estado }),
        ),
        Err(e) => erro(e.into(), &env),
    }
}

pub fn registrar_rotas(server: Server, state: AppState) -> Server {
    let reservar = state.clone();
    server
        .route("ReservarMidiasSemAnalise", move |env| {
            let state = reservar.clone();
            Box::pin(async move { handler_reservar(state.atendimento.as_ref(), env).await })
        })
        .route("RegistrarReanaliseMidia", move |env| {
            let state = state.clone();
            Box::pin(async move { handler_registrar(state.atendimento.as_ref(), env).await })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desfecho_do_payload_recusa_o_que_nao_entende() {
        let de = |v| resultado_do_payload(&v);
        assert!(matches!(
            de(serde_json::json!({"resultado": "analisada", "analise": "uma nota"})),
            Some(ResultadoReanalise::Analisada { .. })
        ));
        // Análise vazia gravada como sucesso tiraria a mídia da fila sem texto.
        assert!(de(serde_json::json!({"resultado": "analisada", "analise": "  "})).is_none());
        assert!(matches!(
            de(serde_json::json!({"resultado": "falhou", "motivo": "x"})),
            Some(ResultadoReanalise::Falhou {
                definitiva: false,
                ..
            })
        ));
        assert!(matches!(
            de(serde_json::json!({"resultado": "adiada", "minutos": 999_999_999})),
            Some(ResultadoReanalise::Adiada {
                minutos: 10_080,
                ..
            })
        ));
        assert!(de(serde_json::json!({"resultado": "adiada"})).is_none());
        assert!(de(serde_json::json!({})).is_none());
    }
}
