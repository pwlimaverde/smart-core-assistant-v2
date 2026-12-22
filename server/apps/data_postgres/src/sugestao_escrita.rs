//! RPCs da sugestão de escrita (plano 46): o preparo de um pedido e a
//! preferência do atendente. O texto digitado não passa por este serviço.
//!
//! A preferência pessoal não gera auditoria, de propósito: é gosto de quem
//! digita. A mudança do padrão da empresa já é auditada pela rota de
//! configuração.

use contracts::Envelope;
use infrastructure_postgres::atendimentos::sugestao_escrita::resolver;
use infrastructure_postgres::tenants::sugestao_escrita::{ConfigSugestaoEscrita, ModoSugestao};
use transport::Server;

use crate::{contexto_do_envelope, erro, id_do_payload, ok_reply, ports, AppState};

/// Chave da instrução de sistema, a mesma que o `ia_engine` lê.
const CHAVE_INSTRUCAO: &str = "PROMPT_SUGESTAO_ESCRITA_SYSTEM";

fn payload_de(env: &Envelope) -> serde_json::Value {
    serde_json::from_slice(&env.payload).unwrap_or_default()
}

fn recusa(msg: &str, env: &Envelope) -> Envelope {
    erro(error_core::AppError::Validation(msg.into()), env)
}

/// Acesso, escolha, modelo e limites num passo só: o que a borda precisa saber
/// antes de chamar a IA.
#[tracing::instrument(skip_all, fields(rpc = "PrepararSugestaoEscrita", tenant_id = %env.tenant_id))]
async fn handler_preparar(
    store: &dyn ports::SugestaoEscritaStore,
    cfg: &ConfigSugestaoEscrita,
    instrucao: &str,
    env: Envelope,
) -> Envelope {
    let Some(atendimento_id) = id_do_payload(&payload_de(&env), "atendimento_id") else {
        return recusa("atendimento não informado", &env);
    };
    let ctx = contexto_do_envelope(&env);
    match store.preferencias(&ctx, atendimento_id).await {
        Ok(p) => {
            let efetiva = resolver(cfg.modo, p);
            ok_reply(
                &env,
                "PrepararSugestaoEscritaReply",
                serde_json::json!({
                    "disponivel": efetiva.disponivel,
                    "ligada": efetiva.ligada,
                    "origem": efetiva.origem,
                    "llm_class": cfg.llm_class,
                    "modelo": cfg.model,
                    "instrucao": instrucao,
                    "pausa_ms": cfg.pausa_ms,
                    "min_caracteres": cfg.min_caracteres,
                    "max_caracteres": cfg.max_caracteres,
                    "teto_usuario_minuto": cfg.teto_usuario_minuto,
                    "teto_tenant_hora": cfg.teto_tenant_hora,
                    "teto_tenant_dia": cfg.teto_tenant_dia,
                }),
            )
        }
        Err(e) => erro(e.into(), &env),
    }
}

/// `atendimento_id` 0 = todas as conversas de quem pede.
#[tracing::instrument(skip_all, fields(rpc = "DefinirSugestaoEscrita", tenant_id = %env.tenant_id))]
async fn handler_definir(
    store: &dyn ports::SugestaoEscritaStore,
    modo: ModoSugestao,
    env: Envelope,
) -> Envelope {
    let p = payload_de(&env);
    let alvo = match p.get("atendimento_id").and_then(|v| v.as_i64()) {
        Some(0) => None,
        _ => match id_do_payload(&p, "atendimento_id") {
            Some(id) => Some(id),
            None => return recusa("atendimento não informado", &env),
        },
    };
    let Some(ligada) = p.get("ligada").and_then(|v| v.as_bool()) else {
        return recusa("escolha não informada", &env);
    };
    if modo == ModoSugestao::Bloqueada {
        return erro(
            error_core::AppError::Conflict(
                "a sugestão de escrita está bloqueada na empresa".into(),
            ),
            &env,
        );
    }
    let ctx = contexto_do_envelope(&env);
    match store.definir(&ctx, alvo, ligada).await {
        Ok(()) => ok_reply(
            &env,
            "DefinirSugestaoEscritaReply",
            serde_json::json!({ "ligada": ligada }),
        ),
        Err(e) => erro(e.into(), &env),
    }
}

/// Rotas à parte da cadeia principal, como as da junção de contatos.
pub fn registrar_rotas(server: Server, state: AppState) -> Server {
    let (s1, s2) = (state.clone(), state);
    server
        .route("PrepararSugestaoEscrita", move |env| {
            let st = s1.clone();
            Box::pin(async move {
                let tenant_id = contexto_do_envelope(&env).tenant_id;
                match st.config_cache.get_config(tenant_id).await {
                    Ok(cfg) => {
                        let instrucao = cfg.prompts.get(CHAVE_INSTRUCAO).map_or("", |v| v);
                        handler_preparar(
                            st.sugestao_escrita.as_ref(),
                            &cfg.sugestao_escrita,
                            instrucao,
                            env,
                        )
                        .await
                    }
                    Err(e) => erro(e.into(), &env),
                }
            })
        })
        .route("DefinirSugestaoEscrita", move |env| {
            let st = s2.clone();
            Box::pin(async move {
                let tenant_id = contexto_do_envelope(&env).tenant_id;
                match st.config_cache.get_config(tenant_id).await {
                    Ok(cfg) => {
                        handler_definir(
                            st.sugestao_escrita.as_ref(),
                            cfg.sugestao_escrita.modo,
                            env,
                        )
                        .await
                    }
                    Err(e) => erro(e.into(), &env),
                }
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::MockSugestaoEscritaStore;
    use contracts::MessageKind;
    use infrastructure_postgres::atendimentos::sugestao_escrita::Preferencias;
    use infrastructure_postgres::DbError;

    fn envelope(corpo: serde_json::Value) -> Envelope {
        Envelope {
            kind: MessageKind::Request as i32,
            method: "Teste".into(),
            tenant_id: uuid::Uuid::nil().to_string(),
            payload: serde_json::to_vec(&corpo).unwrap(),
            ..Default::default()
        }
    }

    fn cfg(modo: ModoSugestao) -> ConfigSugestaoEscrita {
        ConfigSugestaoEscrita {
            modo,
            model: "gemini".into(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn preparo_leva_a_cascata_o_modelo_e_os_limites() {
        for (modo, esperado) in [
            (ModoSugestao::Bloqueada, (false, false, "empresa")),
            (ModoSugestao::Desligada, (true, true, "conversa")),
        ] {
            let mut store = MockSugestaoEscritaStore::new();
            store
                .expect_preferencias()
                .withf(|_, id| *id == 7)
                .returning(|_, _| {
                    Ok(Preferencias {
                        conversa: Some(true),
                        geral: Some(false),
                    })
                });
            let env = envelope(serde_json::json!({ "atendimento_id": 7 }));
            let resp = handler_preparar(&store, &cfg(modo), "seja breve", env).await;
            assert_eq!(resp.kind, MessageKind::Reply as i32);
            let v: serde_json::Value = serde_json::from_slice(&resp.payload).unwrap();
            assert_eq!(v["disponivel"], esperado.0);
            assert_eq!(v["ligada"], esperado.1);
            assert_eq!(v["origem"], esperado.2);
            assert_eq!(v["modelo"], "gemini");
            assert_eq!(v["instrucao"], "seja breve");
            assert_eq!(v["pausa_ms"], 1_000);
            assert_eq!(v["teto_usuario_minuto"], 12);
        }
    }

    #[tokio::test]
    async fn sem_acesso_ao_fluxo_volta_permissao_negada() {
        let mut store = MockSugestaoEscritaStore::new();
        store
            .expect_preferencias()
            .returning(|_, _| Err(DbError::PermissionDenied));
        let env = envelope(serde_json::json!({ "atendimento_id": 7 }));
        let resp = handler_preparar(&store, &cfg(ModoSugestao::Ligada), "", env).await;
        assert_eq!(resp.error.unwrap().code, "AUTH_INSUFFICIENT_SCOPE");
    }

    #[tokio::test]
    async fn definir_separa_conversa_de_todas() {
        for (id, alvo) in [(0, None), (7, Some(7))] {
            let mut store = MockSugestaoEscritaStore::new();
            store
                .expect_definir()
                .times(1)
                .withf(move |_, a, ligada| *a == alvo && *ligada)
                .returning(|_, _, _| Ok(()));
            let env = envelope(serde_json::json!({ "atendimento_id": id, "ligada": true }));
            let resp = handler_definir(&store, ModoSugestao::Desligada, env).await;
            assert_eq!(resp.kind, MessageKind::Reply as i32);
        }
    }

    #[tokio::test]
    async fn pedido_incompleto_ou_bloqueado_nao_grava() {
        let store = MockSugestaoEscritaStore::new();
        for (modo, corpo) in [
            (ModoSugestao::Ligada, serde_json::json!({ "ligada": true })),
            (
                ModoSugestao::Ligada,
                serde_json::json!({ "atendimento_id": -1, "ligada": true }),
            ),
            (
                ModoSugestao::Ligada,
                serde_json::json!({ "atendimento_id": 7 }),
            ),
            (
                ModoSugestao::Bloqueada,
                serde_json::json!({ "atendimento_id": 7, "ligada": true }),
            ),
        ] {
            let resp = handler_definir(&store, modo, envelope(corpo)).await;
            assert_eq!(resp.kind, MessageKind::Error as i32);
        }
    }
}
