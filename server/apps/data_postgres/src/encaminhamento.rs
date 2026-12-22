//! Handlers do encaminhamento de mídia entre atendimentos.
//!
//! As regras e o SQL estão em
//! `infrastructure_postgres::atendimentos::encaminhamento`; aqui ficam a leitura
//! do payload, a tradução de erro e a auditoria.

use contracts::Envelope;
use error_core::AppError;
use infrastructure_postgres::atendimentos::encaminhamento::{
    Copiado, Gravacao, Pedido, Preparacao, Recusa, ResultadoDoDestino,
};
use uuid::Uuid;

use crate::ports::{AtendimentoStore, AuditPort};
use crate::{contexto_do_envelope, erro, ok_reply};

/// O teto por hora é o único que se resolve esperando: a borda o devolve como
/// limite excedido, e não como dado inválido.
fn erro_da_recusa(recusa: Recusa) -> AppError {
    match recusa {
        Recusa::LimitePorHora => AppError::RateLimit(recusa.to_string()),
        outra => AppError::Validation(outra.to_string()),
    }
}

fn id_positivo(valor: Option<&serde_json::Value>) -> Option<i32> {
    valor
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok())
        .filter(|v| *v > 0)
}

/// Lista de ids; qualquer item ilegível invalida a lista, para não encaminhar a
/// menos destinos do que o atendente marcou sem avisar.
fn ids_do_payload(payload: &serde_json::Value, campo: &str) -> Option<Vec<i32>> {
    payload
        .get(campo)?
        .as_array()?
        .iter()
        .map(|v| id_positivo(Some(v)))
        .collect()
}

fn ler_pedido(payload: &serde_json::Value) -> Result<Pedido, AppError> {
    let invalido = |campo: &str| AppError::Validation(format!("{campo} ausente ou inválido"));
    Ok(Pedido {
        mensagem_id: id_positivo(payload.get("mensagem_id"))
            .ok_or_else(|| invalido("mensagem_id"))?,
        atendimento_ids: ids_do_payload(payload, "atendimento_ids")
            .ok_or_else(|| invalido("atendimento_ids"))?,
        legenda: payload
            .get("legenda")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        // Obrigatório: sem ele, um clique duplo encaminharia duas vezes.
        action_id: payload
            .get("action_id")
            .and_then(|v| v.as_str())
            .and_then(|v| Uuid::parse_str(v).ok())
            .ok_or_else(|| invalido("action_id"))?,
    })
}

fn payload_de(env: &Envelope) -> serde_json::Value {
    serde_json::from_slice(&env.payload).unwrap_or_default()
}

pub async fn handler_listar_destinos(store: &dyn AtendimentoStore, env: Envelope) -> Envelope {
    let payload = payload_de(&env);
    let Some(mensagem_id) = id_positivo(payload.get("mensagem_id")) else {
        return erro(
            AppError::Validation("mensagem_id ausente ou inválido".into()),
            &env,
        );
    };
    let busca = payload
        .get("busca")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let limit = payload
        .get("limit")
        .and_then(|v| v.as_i64())
        .filter(|v| *v > 0)
        .unwrap_or(20);

    match store
        .listar_destinos_encaminhamento(&contexto_do_envelope(&env), mensagem_id, busca, limit)
        .await
    {
        Ok(Ok(destinos)) => ok_reply(
            &env,
            "ListarDestinosEncaminhamentoReply",
            serde_json::json!({ "destinos": destinos }),
        ),
        Ok(Err(recusa)) => erro(erro_da_recusa(recusa), &env),
        Err(e) => erro(e.into(), &env),
    }
}

/// Etapa 1. `aplicado: true` = o mesmo pedido já foi gravado e `resultados` é a
/// resposta final; senão, `copias` diz o que a borda deve copiar.
pub async fn handler_preparar(store: &dyn AtendimentoStore, env: Envelope) -> Envelope {
    let pedido = match ler_pedido(&payload_de(&env)) {
        Ok(p) => p,
        Err(e) => return erro(e, &env),
    };
    let corpo = match store
        .preparar_encaminhamento(&contexto_do_envelope(&env), pedido)
        .await
    {
        Ok(Preparacao::JaAplicado(resultados)) => {
            serde_json::json!({ "aplicado": true, "resultados": resultados })
        }
        Ok(Preparacao::Pronto {
            chave_origem,
            mimetype,
            copias,
            recusados,
        }) => serde_json::json!({
            "aplicado": false,
            "chave_origem": chave_origem,
            "mimetype": mimetype,
            "copias": copias,
            "resultados": recusados,
        }),
        Ok(Preparacao::Recusado(recusa)) => return erro(erro_da_recusa(recusa), &env),
        Err(e) => return erro(e.into(), &env),
    };
    ok_reply(&env, "PrepararEncaminhamentoReply", corpo)
}

/// Etapa 2. Auditada uma vez por lote (`mensagem.midia_encaminhada`), só com ids,
/// categoria e tamanho.
pub async fn handler_encaminhar(
    store: &dyn AtendimentoStore,
    audit: &dyn AuditPort,
    env: Envelope,
) -> Envelope {
    let payload = payload_de(&env);
    let pedido = match ler_pedido(&payload) {
        Ok(p) => p,
        Err(e) => return erro(e, &env),
    };
    let categoria = payload
        .get("categoria")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let bytes = payload.get("bytes").and_then(|v| v.as_i64()).unwrap_or(0);
    let copiados = ids_do_payload(&payload, "copiados");
    let (Some(atendimento_ids), false, true) = (copiados, categoria.is_empty(), bytes > 0) else {
        return erro(
            AppError::Validation("a mídia não passou pela conferência e pela cópia".into()),
            &env,
        );
    };

    let (mensagem_id, lote) = (pedido.mensagem_id, pedido.action_id);
    let copiado = Copiado {
        categoria: categoria.clone(),
        bytes,
        atendimento_ids,
    };
    match store
        .gravar_encaminhamento(
            &contexto_do_envelope(&env),
            pedido,
            copiado,
            &env.traceparent,
        )
        .await
    {
        Ok(Gravacao::Gravado {
            resultados,
            gravado_de,
        }) => {
            if let Some(atendimento_origem) = gravado_de {
                auditar(
                    audit,
                    &env,
                    lote,
                    mensagem_id,
                    atendimento_origem,
                    &resultados,
                    &categoria,
                    bytes,
                )
                .await;
            }
            ok_reply(
                &env,
                "EncaminharMidiaReply",
                serde_json::json!({ "resultados": resultados }),
            )
        }
        Ok(Gravacao::Recusado(recusa)) => erro(erro_da_recusa(recusa), &env),
        Err(e) => erro(e.into(), &env),
    }
}

#[allow(clippy::too_many_arguments)]
async fn auditar(
    audit: &dyn AuditPort,
    env: &Envelope,
    lote: Uuid,
    mensagem_id: i32,
    atendimento_origem: i32,
    resultados: &[ResultadoDoDestino],
    categoria: &str,
    bytes: i64,
) {
    let aceitos: Vec<_> = resultados.iter().filter(|r| r.aceito).collect();
    audit
        .publish(
            env,
            "mensagem.midia_encaminhada",
            format!(
                "mídia ({categoria}, {bytes} bytes) encaminhada do atendimento \
                 {atendimento_origem} para {} atendimento(s)",
                aceitos.len()
            ),
            serde_json::json!({
                "encaminhamento_id": lote,
                "mensagem_origem_id": mensagem_id,
                "atendimento_origem_id": atendimento_origem,
                "atendimentos_destino": aceitos.iter().map(|r| r.atendimento_id).collect::<Vec<_>>(),
                "mensagens_criadas": aceitos.iter().map(|r| r.message_id).collect::<Vec<_>>(),
                "categoria": categoria,
                "bytes": bytes,
            }),
        )
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{MockAtendimentoStore, MockAuditPort};
    use contracts::MessageKind;

    fn env(payload: serde_json::Value) -> Envelope {
        Envelope {
            tenant_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
            method: "EncaminharMidia".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        }
    }

    fn pedido() -> serde_json::Value {
        serde_json::json!({
            "mensagem_id": 9,
            "atendimento_ids": [1, 2],
            "legenda": "segredo da legenda",
            "action_id": "0190a000-0000-7000-8000-000000000001",
            "categoria": "image",
            "bytes": 2048,
            "copiados": [1],
        })
    }

    fn resultados() -> Vec<ResultadoDoDestino> {
        vec![
            ResultadoDoDestino {
                atendimento_id: 1,
                aceito: true,
                message_id: 77,
                motivo: String::new(),
            },
            ResultadoDoDestino {
                atendimento_id: 2,
                aceito: false,
                message_id: 0,
                motivo: "Não foi possível copiar o arquivo".into(),
            },
        ]
    }

    #[tokio::test]
    async fn encaminhar_audita_uma_vez_sem_dado_pessoal() {
        let mut store = MockAtendimentoStore::new();
        store
            .expect_gravar_encaminhamento()
            .withf(|_, p, c, _| p.atendimento_ids == [1, 2] && c.atendimento_ids == [1])
            .times(1)
            .returning(|_, _, _, _| {
                Ok(Gravacao::Gravado {
                    resultados: resultados(),
                    gravado_de: Some(5),
                })
            });
        let mut audit = MockAuditPort::new();
        audit
            .expect_publish()
            .withf(|_, evento, mensagem, contexto| {
                evento == "mensagem.midia_encaminhada"
                    && contexto["atendimentos_destino"] == serde_json::json!([1])
                    && contexto["atendimento_origem_id"] == 5
                    && !contexto.to_string().contains("segredo")
                    && !mensagem.contains("segredo")
            })
            .times(1)
            .returning(|_, _, _, _| ());

        let resp = handler_encaminhar(&store, &audit, env(pedido())).await;
        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(corpo["resultados"][0]["message_id"], 77);
        assert_eq!(corpo["resultados"][1]["aceito"], false);
    }

    #[tokio::test]
    async fn repeticao_devolve_o_resultado_sem_auditar_de_novo() {
        let mut store = MockAtendimentoStore::new();
        store
            .expect_gravar_encaminhamento()
            .returning(|_, _, _, _| {
                Ok(Gravacao::Gravado {
                    resultados: resultados(),
                    gravado_de: None,
                })
            });
        let mut audit = MockAuditPort::new();
        audit.expect_publish().never();
        let resp = handler_encaminhar(&store, &audit, env(pedido())).await;
        assert_eq!(resp.kind, MessageKind::Reply as i32);
    }

    #[tokio::test]
    async fn sem_conferencia_ou_sem_action_id_nao_chega_ao_banco() {
        let store = MockAtendimentoStore::new();
        let mut audit = MockAuditPort::new();
        audit.expect_publish().never();
        for campo in ["categoria", "bytes", "copiados", "action_id", "mensagem_id"] {
            let mut p = pedido();
            p.as_object_mut().unwrap().remove(campo);
            let resp = handler_encaminhar(&store, &audit, env(p)).await;
            assert_eq!(resp.kind, MessageKind::Error as i32, "{campo}");
        }
    }

    #[tokio::test]
    async fn teto_por_hora_chega_como_limite_excedido() {
        let mut store = MockAtendimentoStore::new();
        store
            .expect_preparar_encaminhamento()
            .returning(|_, _| Ok(Preparacao::Recusado(Recusa::LimitePorHora)));
        let resp = handler_preparar(&store, env(pedido())).await;
        assert_eq!(resp.error.unwrap().code, "RATE_LIMIT_EXCEEDED");
    }

    #[test]
    fn id_ilegivel_invalida_a_lista_inteira() {
        let p = serde_json::json!({ "ids": [1, "x", 3] });
        assert!(ids_do_payload(&p, "ids").is_none());
        let p = serde_json::json!({ "ids": [1, 0] });
        assert!(ids_do_payload(&p, "ids").is_none());
    }
}
