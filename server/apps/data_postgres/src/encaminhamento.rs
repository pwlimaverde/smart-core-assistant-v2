//! Handlers do encaminhamento de mensagens entre atendimentos.
//!
//! As regras e o SQL estão em
//! `infrastructure_postgres::atendimentos::encaminhamento`; aqui ficam a leitura
//! do payload, a tradução de erro e a auditoria.

use contracts::Envelope;
use error_core::AppError;
use infrastructure_postgres::atendimentos::encaminhamento::{
    Conferido, Gravacao, MidiaConferida, Pedido, Preparacao, Recusa, ResultadoDoDestino,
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
/// menos do que o atendente marcou sem avisar.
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
        mensagem_ids: ids_do_payload(payload, "mensagem_ids")
            .ok_or_else(|| invalido("mensagem_ids"))?,
        atendimento_ids: ids_do_payload(payload, "atendimento_ids")
            .ok_or_else(|| invalido("atendimento_ids"))?,
        legenda: payload
            .get("legenda")
            .and_then(|v| v.as_str())
            .map(str::to_string),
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
/// resposta final; senão, `midias` diz o que a borda deve conferir e `copias`, o
/// que copiar. Seleção só de texto volta sem nenhuma das duas.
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
            midias,
            copias,
            aceitos,
            recusados,
        }) => serde_json::json!({
            "aplicado": false,
            "midias": midias,
            "copias": copias,
            "aceitos": aceitos,
            "resultados": recusados,
        }),
        Ok(Preparacao::Recusado(recusa)) => return erro(erro_da_recusa(recusa), &env),
        Err(e) => return erro(e.into(), &env),
    };
    ok_reply(&env, "PrepararEncaminhamentoReply", corpo)
}

/// Etapa 2. Auditada uma vez por lote, só com ids, categorias e tamanho:
/// `mensagem.midia_encaminhada` para a mídia avulsa e
/// `mensagem.selecao_encaminhada` para as mensagens selecionadas na conversa.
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
    let Some(conferido) = ler_conferido(&payload) else {
        return erro(
            AppError::Validation("a mídia não passou pela conferência e pela cópia".into()),
            &env,
        );
    };

    match store
        .gravar_encaminhamento(
            &contexto_do_envelope(&env),
            pedido.clone(),
            conferido.clone(),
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
                    &pedido,
                    &conferido,
                    atendimento_origem,
                    &resultados,
                )
                .await;
            }
            ok_reply(
                &env,
                "EncaminharMensagensReply",
                serde_json::json!({ "resultados": resultados }),
            )
        }
        Ok(Gravacao::Recusado(recusa)) => erro(erro_da_recusa(recusa), &env),
        Err(e) => erro(e.into(), &env),
    }
}

/// `None` quando falta alguma parte ou uma mídia veio sem categoria ou tamanho.
fn ler_conferido(payload: &serde_json::Value) -> Option<Conferido> {
    let midias: Vec<MidiaConferida> =
        serde_json::from_value(payload.get("conferidas")?.clone()).ok()?;
    if midias
        .iter()
        .any(|m| m.categoria.is_empty() || m.bytes <= 0)
    {
        return None;
    }
    Some(Conferido {
        midias,
        atendimento_ids: ids_do_payload(payload, "copiados")?,
    })
}

async fn auditar(
    audit: &dyn AuditPort,
    env: &Envelope,
    pedido: &Pedido,
    conferido: &Conferido,
    atendimento_origem: i32,
    resultados: &[ResultadoDoDestino],
) {
    let aceitos: Vec<_> = resultados.iter().filter(|r| r.aceito).collect();
    let mensagens = pedido.mensagem_ids.len();
    let bytes: i64 = conferido.midias.iter().map(|m| m.bytes).sum();
    let evento = if pedido.legenda.is_some() {
        "mensagem.midia_encaminhada"
    } else {
        "mensagem.selecao_encaminhada"
    };
    audit
        .publish(
            env,
            evento,
            format!(
                "{mensagens} mensagem(ns), {} com mídia ({bytes} bytes), encaminhada(s) do \
                 atendimento {atendimento_origem} para {} atendimento(s)",
                conferido.midias.len(),
                aceitos.len()
            ),
            serde_json::json!({
                "encaminhamento_id": pedido.action_id,
                "mensagens_origem": pedido.mensagem_ids,
                "atendimento_origem_id": atendimento_origem,
                "atendimentos_destino": aceitos.iter().map(|r| r.atendimento_id).collect::<Vec<_>>(),
                "mensagens_criadas": aceitos.iter().flat_map(|r| &r.message_ids).collect::<Vec<_>>(),
                "categorias": conferido.midias.iter().map(|m| &m.categoria).collect::<Vec<_>>(),
                "textos": mensagens.saturating_sub(conferido.midias.len()),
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
            method: "EncaminharMensagens".to_string(),
            payload: serde_json::to_vec(&payload).unwrap(),
            ..Default::default()
        }
    }

    fn pedido() -> serde_json::Value {
        serde_json::json!({
            "mensagem_ids": [9],
            "atendimento_ids": [1, 2],
            "legenda": "segredo da legenda",
            "action_id": "0190a000-0000-7000-8000-000000000001",
            "conferidas": [{ "mensagem_id": 9, "categoria": "image", "bytes": 2048 }],
            "copiados": [1],
        })
    }

    fn resultados() -> Vec<ResultadoDoDestino> {
        vec![
            ResultadoDoDestino {
                atendimento_id: 1,
                aceito: true,
                message_id: 77,
                message_ids: vec![77],
                motivo: String::new(),
            },
            ResultadoDoDestino {
                atendimento_id: 2,
                aceito: false,
                message_id: 0,
                message_ids: vec![],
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

    /// Seleção com texto e áudio: um evento só, com ids e contagens, sem legenda
    /// no pedido.
    #[tokio::test]
    async fn selecao_audita_o_lote_inteiro_num_evento() {
        let mut store = MockAtendimentoStore::new();
        store
            .expect_gravar_encaminhamento()
            .withf(|_, p, c, _| {
                p.mensagem_ids == [8, 9] && p.legenda.is_none() && c.midias.len() == 1
            })
            .times(1)
            .returning(|_, _, _, _| {
                Ok(Gravacao::Gravado {
                    resultados: vec![ResultadoDoDestino {
                        atendimento_id: 1,
                        aceito: true,
                        message_id: 77,
                        message_ids: vec![77, 78],
                        motivo: String::new(),
                    }],
                    gravado_de: Some(5),
                })
            });
        let mut audit = MockAuditPort::new();
        audit
            .expect_publish()
            .withf(|_, evento, _, contexto| {
                evento == "mensagem.selecao_encaminhada"
                    && contexto["mensagens_origem"] == serde_json::json!([8, 9])
                    && contexto["mensagens_criadas"] == serde_json::json!([77, 78])
                    && contexto["textos"] == 1
            })
            .times(1)
            .returning(|_, _, _, _| ());
        let resp = handler_encaminhar(
            &store,
            &audit,
            env(serde_json::json!({
                "mensagem_ids": [8, 9],
                "atendimento_ids": [1],
                "legenda": null,
                "action_id": "0190a000-0000-7000-8000-000000000002",
                "conferidas": [{ "mensagem_id": 9, "categoria": "audio", "bytes": 10 }],
                "copiados": [1],
            })),
        )
        .await;
        assert_eq!(resp.kind, MessageKind::Reply as i32);
        let corpo: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
        assert_eq!(
            corpo["resultados"][0]["message_ids"],
            serde_json::json!([77, 78])
        );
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
        for campo in ["conferidas", "copiados", "action_id", "mensagem_ids"] {
            let mut p = pedido();
            p.as_object_mut().unwrap().remove(campo);
            let resp = handler_encaminhar(&store, &audit, env(p)).await;
            assert_eq!(resp.kind, MessageKind::Error as i32, "{campo}");
        }
        for (campo, valor) in [("categoria", "".into()), ("bytes", serde_json::json!(0))] {
            let mut p = pedido();
            p["conferidas"][0][campo] = valor;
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
