//! RPCs da junção de contatos (plano 47, F5): prévia, juntar, lista, desfazer,
//! sugestões e "não são a mesma pessoa"; e, para o worker, a limpeza diária.
//!
//! A auditoria leva ids, contagens, nomes de campo e o lado escolhido, nunca o
//! valor. As mensagens de recusa são fixas: elas também vão para o log.

use contracts::Envelope;
use domain_contatos::uniao::{Escolhas, Lado, CAMPOS_COM_ESCOLHA, DIAS_PARA_DESFAZER};
use infrastructure_postgres::clientes::uniao::{DesfechoReversao, DesfechoUniao};
use observability::usage_metrics::registrar_contato_uniao;
use transport::Server;

use crate::{contexto_do_envelope, erro, id_do_payload, ok_reply, ports, AppState};

/// Quantas junções a lista mostra.
const LIMITE_LISTA: i64 = 100;

fn payload_de(env: &Envelope) -> serde_json::Value {
    serde_json::from_slice(&env.payload).unwrap_or_default()
}

fn recusa(msg: &str, env: &Envelope) -> Envelope {
    erro(error_core::AppError::Validation(msg.into()), env)
}

fn conflito(msg: String, env: &Envelope) -> Envelope {
    erro(error_core::AppError::Conflict(msg), env)
}

/// Os dois contatos do pedido, que têm de ser diferentes.
fn dupla(p: &serde_json::Value, um: &str, outro: &str) -> Result<(i32, i32), &'static str> {
    match (id_do_payload(p, um), id_do_payload(p, outro)) {
        (Some(a), Some(b)) if a == b => Err("escolha dois contatos diferentes"),
        (Some(a), Some(b)) => Ok((a, b)),
        _ => Err("contato não informado"),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "PreverUniaoDeContatos", tenant_id = %env.tenant_id))]
async fn handler_prever(store: &dyn ports::UniaoStore, env: Envelope) -> Envelope {
    let (principal, unido) = match dupla(&payload_de(&env), "principal_id", "unido_id") {
        Ok(d) => d,
        Err(m) => return recusa(m, &env),
    };
    let ctx = contexto_do_envelope(&env);
    match store.prever(&ctx, principal, unido).await {
        Ok(Some(previa)) => match serde_json::to_value(&previa) {
            Ok(v) => ok_reply(&env, "PreverUniaoDeContatosReply", v),
            Err(e) => erro(error_core::AppError::Internal(e.to_string()), &env),
        },
        Ok(None) => recusa("contato não encontrado", &env),
        Err(e) => erro(e.into(), &env),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "JuntarContatos", tenant_id = %env.tenant_id))]
async fn handler_juntar(
    store: &dyn ports::UniaoStore,
    audit: &dyn ports::AuditPort,
    env: Envelope,
) -> Envelope {
    let p = payload_de(&env);
    let (principal, unido) = match dupla(&p, "principal_id", "unido_id") {
        Ok(d) => d,
        Err(m) => return recusa(m, &env),
    };
    let resumo = p.get("resumo").and_then(|v| v.as_str()).unwrap_or_default();
    if resumo.is_empty() {
        return recusa("confira a prévia antes de juntar", &env);
    }
    let mut escolhas = Escolhas::new();
    for campo in p
        .get("campos_do_unido")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
    {
        if !CAMPOS_COM_ESCOLHA.contains(&campo) {
            return recusa("campo desconhecido na escolha", &env);
        }
        escolhas.insert(campo.to_string(), Lado::Unido);
    }
    let ctx = contexto_do_envelope(&env);
    let feito = store
        .juntar(&ctx, principal, unido, escolhas.clone(), resumo.to_string())
        .await;
    match feito {
        Ok(DesfechoUniao::Feita(r)) => {
            registrar_contato_uniao("juntar", "ok");
            audit
                .publish(
                    &env,
                    "contato.unido",
                    format!("Contato {unido} juntado ao contato {principal}"),
                    serde_json::json!({
                        "uniao_id": r.uniao_id,
                        "principal_id": principal,
                        "unido_id": unido,
                        "escolhas": escolhas,
                        "conversas": r.conversas,
                        "numeros": r.numeros,
                        "emails": r.emails,
                        "empresas": r.empresas,
                    }),
                )
                .await;
            ok_reply(
                &env,
                "JuntarContatosReply",
                serde_json::json!({
                    "uniao_id": r.uniao_id,
                    "conversas": r.conversas,
                    "numeros": r.numeros,
                    "emails": r.emails,
                    "empresas": r.empresas,
                }),
            )
        }
        Ok(DesfechoUniao::NaoEncontrado) => {
            registrar_contato_uniao("juntar", "recusado");
            recusa("contato não encontrado", &env)
        }
        Ok(DesfechoUniao::Mudou) => {
            registrar_contato_uniao("juntar", "recusado");
            conflito(
                "um dos contatos mudou depois da prévia. Confira de novo.".into(),
                &env,
            )
        }
        Err(e) if e.foi_corrida() => {
            registrar_contato_uniao("juntar", "recusado");
            conflito(
                "os contatos foram alterados neste instante. Confira a prévia e tente de novo."
                    .into(),
                &env,
            )
        }
        Err(e) => {
            registrar_contato_uniao("juntar", "erro");
            erro(e.into(), &env)
        }
    }
}

#[tracing::instrument(skip_all, fields(rpc = "ListarUnioesDeContatos", tenant_id = %env.tenant_id))]
async fn handler_listar(store: &dyn ports::UniaoStore, env: Envelope) -> Envelope {
    let ctx = contexto_do_envelope(&env);
    match store.listar(&ctx, LIMITE_LISTA).await {
        Ok(itens) => ok_reply(
            &env,
            "ListarUnioesDeContatosReply",
            serde_json::json!({ "itens": itens }),
        ),
        Err(e) => erro(e.into(), &env),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "DesfazerUniaoDeContatos", tenant_id = %env.tenant_id))]
async fn handler_desfazer(
    store: &dyn ports::UniaoStore,
    audit: &dyn ports::AuditPort,
    env: Envelope,
) -> Envelope {
    let Some(uniao_id) = id_do_payload(&payload_de(&env), "uniao_id") else {
        return recusa("junção não informada", &env);
    };
    let ctx = contexto_do_envelope(&env);
    let desfecho = store.desfazer(&ctx, uniao_id).await;
    registrar_contato_uniao(
        "desfazer",
        match &desfecho {
            Ok(DesfechoReversao::Desfeita { .. }) => "ok",
            Ok(_) => "recusado",
            Err(e) if e.foi_corrida() => "recusado",
            Err(_) => "erro",
        },
    );
    match desfecho {
        Ok(DesfechoReversao::Desfeita {
            principal_id,
            unido_id,
            campos_mantidos,
            conversas,
        }) => {
            audit
                .publish(
                    &env,
                    "contato.uniao_desfeita",
                    format!("Junção {uniao_id} desfeita"),
                    serde_json::json!({
                        "uniao_id": uniao_id,
                        "principal_id": principal_id,
                        "unido_id": unido_id,
                        "campos_mantidos": campos_mantidos,
                        "conversas": conversas,
                    }),
                )
                .await;
            ok_reply(
                &env,
                "DesfazerUniaoDeContatosReply",
                serde_json::json!({
                    "principal_id": principal_id,
                    "unido_id": unido_id,
                    "campos_mantidos": campos_mantidos,
                    "conversas": conversas,
                }),
            )
        }
        Ok(DesfechoReversao::NaoEncontrada) => recusa("junção não encontrada", &env),
        Ok(DesfechoReversao::JaDesfeita) => conflito("esta junção já foi desfeita".into(), &env),
        Ok(DesfechoReversao::ForaDoPrazo) => conflito(
            format!(
                "não dá mais para desfazer: o prazo é de {DIAS_PARA_DESFAZER} dias, enquanto o \
                 contato existir"
            ),
            &env,
        ),
        Ok(DesfechoReversao::HaMaisNova) => conflito(
            "há uma junção mais nova com um destes contatos. Desfaça-a antes.".into(),
            &env,
        ),
        Ok(DesfechoReversao::NumeroSaiu) => conflito(
            "um número que veio na junção já não está neste contato, e por isso ela não pode \
             ser desfeita"
                .into(),
            &env,
        ),
        Err(e) if e.foi_corrida() => conflito(
            "os contatos foram alterados neste instante. Tente de novo.".into(),
            &env,
        ),
        Err(e) => erro(e.into(), &env),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "ListarSugestoesDeUniao", tenant_id = %env.tenant_id))]
async fn handler_sugestoes(store: &dyn ports::UniaoStore, env: Envelope) -> Envelope {
    let ctx = contexto_do_envelope(&env);
    match store.sugerir(&ctx).await {
        Ok(itens) => ok_reply(
            &env,
            "ListarSugestoesDeUniaoReply",
            serde_json::json!({ "itens": itens }),
        ),
        Err(e) => erro(e.into(), &env),
    }
}

#[tracing::instrument(skip_all, fields(rpc = "MarcarContatosDistintos", tenant_id = %env.tenant_id))]
async fn handler_distintos(
    store: &dyn ports::UniaoStore,
    audit: &dyn ports::AuditPort,
    env: Envelope,
) -> Envelope {
    let (a, b) = match dupla(&payload_de(&env), "contato_a_id", "contato_b_id") {
        Ok(d) => d,
        Err(m) => return recusa(m, &env),
    };
    let ctx = contexto_do_envelope(&env);
    match store.marcar_distintos(&ctx, a, b).await {
        Ok(true) => {
            audit
                .publish(
                    &env,
                    "contato.marcado_distinto",
                    format!("Contatos {a} e {b} não são a mesma pessoa"),
                    serde_json::json!({ "contato_a_id": a, "contato_b_id": b }),
                )
                .await;
            ok_reply(
                &env,
                "MarcarContatosDistintosReply",
                serde_json::json!({ "sucesso": true }),
            )
        }
        Ok(false) => recusa("contato não encontrado", &env),
        Err(e) => erro(e.into(), &env),
    }
}

/// Chamada pelo worker uma vez por dia, para todos os tenants.
#[tracing::instrument(skip_all, fields(rpc = "LimparFotosDeUniao"))]
async fn handler_limpar(store: &dyn ports::UniaoStore, env: Envelope) -> Envelope {
    match store.apagar_fotos_vencidas().await {
        Ok(n) => ok_reply(
            &env,
            "LimparFotosDeUniaoReply",
            serde_json::json!({ "apagadas": n }),
        ),
        Err(e) => erro(e.into(), &env),
    }
}

/// Rotas da junção, à parte da cadeia principal pelo mesmo motivo de
/// `transferencia_rpc::registrar_rotas`.
pub fn registrar_rotas(server: Server, state: AppState) -> Server {
    let (s1, s2, s3, s4, s5, s6, s7) = (
        state.clone(),
        state.clone(),
        state.clone(),
        state.clone(),
        state.clone(),
        state.clone(),
        state,
    );
    server
        .route("PreverUniaoDeContatos", move |env| {
            let st = s1.clone();
            Box::pin(async move { handler_prever(st.uniao.as_ref(), env).await })
        })
        .route("JuntarContatos", move |env| {
            let st = s2.clone();
            Box::pin(async move { handler_juntar(st.uniao.as_ref(), st.audit.as_ref(), env).await })
        })
        .route("ListarUnioesDeContatos", move |env| {
            let st = s3.clone();
            Box::pin(async move { handler_listar(st.uniao.as_ref(), env).await })
        })
        .route("DesfazerUniaoDeContatos", move |env| {
            let st = s4.clone();
            Box::pin(
                async move { handler_desfazer(st.uniao.as_ref(), st.audit.as_ref(), env).await },
            )
        })
        .route("ListarSugestoesDeUniao", move |env| {
            let st = s5.clone();
            Box::pin(async move { handler_sugestoes(st.uniao.as_ref(), env).await })
        })
        .route("MarcarContatosDistintos", move |env| {
            let st = s6.clone();
            Box::pin(
                async move { handler_distintos(st.uniao.as_ref(), st.audit.as_ref(), env).await },
            )
        })
        .route("LimparFotosDeUniao", move |env| {
            let st = s7.clone();
            Box::pin(async move { handler_limpar(st.uniao.as_ref(), env).await })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{MockAuditPort, MockUniaoStore};
    use contracts::MessageKind;
    use infrastructure_postgres::clientes::uniao::ResultadoUniao;

    fn envelope(metodo: &str, corpo: serde_json::Value) -> Envelope {
        Envelope {
            kind: MessageKind::Request as i32,
            method: metodo.into(),
            tenant_id: uuid::Uuid::nil().to_string(),
            payload: serde_json::to_vec(&corpo).unwrap(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn juntar_audita_o_lado_escolhido_e_nunca_o_valor() {
        let mut store = MockUniaoStore::new();
        store
            .expect_juntar()
            .times(1)
            .withf(|_, p, u, escolhas, resumo| {
                (*p, *u, resumo.as_str()) == (7, 9, "abc")
                    && escolhas.get("cargo") == Some(&Lado::Unido)
                    && escolhas.len() == 1
            })
            .returning(|_, _, _, _, _| {
                Ok(DesfechoUniao::Feita(ResultadoUniao {
                    uniao_id: 3,
                    conversas: 2,
                    numeros: 1,
                    emails: 0,
                    empresas: 1,
                }))
            });
        let mut audit = MockAuditPort::new();
        audit
            .expect_publish()
            .times(1)
            .withf(|_, evento, _, ctx| {
                evento == "contato.unido"
                    && ctx["escolhas"] == serde_json::json!({ "cargo": "unido" })
                    && ctx["conversas"] == 2
            })
            .returning(|_, _, _, _| ());
        let resp = handler_juntar(
            &store,
            &audit,
            envelope(
                "JuntarContatos",
                serde_json::json!({
                    "principal_id": 7, "unido_id": 9, "resumo": "abc",
                    "campos_do_unido": ["cargo"]
                }),
            ),
        )
        .await;
        assert_eq!(resp.kind, MessageKind::Reply as i32);
    }

    #[tokio::test]
    async fn pedido_incompleto_nao_chega_ao_banco() {
        let (store, audit) = (MockUniaoStore::new(), MockAuditPort::new());
        for corpo in [
            serde_json::json!({ "principal_id": 7, "unido_id": 7, "resumo": "abc" }),
            serde_json::json!({ "principal_id": 7, "resumo": "abc" }),
            serde_json::json!({ "principal_id": 7, "unido_id": 9 }),
            serde_json::json!({
                "principal_id": 7, "unido_id": 9, "resumo": "abc",
                "campos_do_unido": ["telefone"]
            }),
        ] {
            let resp = handler_juntar(&store, &audit, envelope("JuntarContatos", corpo)).await;
            assert_eq!(resp.kind, MessageKind::Error as i32);
        }
    }

    #[tokio::test]
    async fn recusas_nao_sao_auditadas() {
        let audit = MockAuditPort::new();
        for desfecho in [
            DesfechoReversao::NaoEncontrada,
            DesfechoReversao::JaDesfeita,
            DesfechoReversao::ForaDoPrazo,
            DesfechoReversao::HaMaisNova,
            DesfechoReversao::NumeroSaiu,
        ] {
            let mut store = MockUniaoStore::new();
            store
                .expect_desfazer()
                .returning(move |_, _| Ok(desfecho.clone()));
            let env = envelope(
                "DesfazerUniaoDeContatos",
                serde_json::json!({ "uniao_id": 3 }),
            );
            let resp = handler_desfazer(&store, &audit, env).await;
            assert_eq!(resp.kind, MessageKind::Error as i32);
        }
    }
}
