// application/src/auth/refresh.rs (comentários em pt-br)
use contracts::MessageKind;
use error_core::AppError;
use std::time::Duration;
use uuid::Uuid;

use crate::auth::login::montar_envelope_request;
use crate::jwt::{self, Claims};
use crate::tokens::{gerar_refresh_token, hash_refresh_token};

/// Marcador estável usado entre data_redis -> application -> runtime_api para sinalizar
/// reuso de refresh token rotacionado (possível roubo de sessão). A runtime_api detecta
/// este marcador e publica o evento de segurança `token_reuse_detected`.
pub const REUSE_MARKER: &str = "token_reuse_detected";

/// Realiza a rotação do token de refresh (Refresh Token Rotation).
/// Lê o token atual, confirma o usuário, guarda o novo e só então invalida o
/// antigo, mantendo a mesma família de rotação e prevenindo ataques de replay.
///
/// **O token só é gasto no último passo.** Rotacionar primeiro deixava uma falha
/// passageira do banco com o token já consumido e sem substituto: a tentativa
/// seguinte do cliente parecia reuso e revogava a família inteira.
// O refresh token fica fora do span (credencial); correlação via traceparent.
#[tracing::instrument(skip_all, fields(traceparent = %traceparent))]
pub async fn refresh(
    deps: &crate::auth::login::AuthDeps,
    traceparent: &str,
    refresh_token: &str,
) -> Result<serde_json::Value, AppError> {
    // 1. Gerar hash do refresh token fornecido pelo cliente
    let refresh_hash = hash_refresh_token(refresh_token);

    // 2. Ler o registro sem gastar o token (o reuso já é detectado aqui)
    let reg_refresh =
        chamar_refresh_store(deps, traceparent, "InspectRefreshToken", &refresh_hash).await?;

    let user_id = reg_refresh
        .get("user_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let tenant_str = reg_refresh
        .get("tenant_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    // O tenant nil (Uuid::nil) é o marcador de contexto global do superusuário (foi assim
    // que o login persistiu o refresh). Tratamos nil/vazio como "sem tenant" para não
    // emitir um JWT com tenant_id falso para superusuários.
    let tenant_opt = Uuid::parse_str(tenant_str).ok().filter(|u| !u.is_nil());
    let family_id = reg_refresh
        .get("family_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    // Como os escopos precisam vir do usuário ativo, fazemos um lookup no data_postgres
    // buscando as informações do usuário atualizado (evita emitir JWT novo para usuário
    // inativo/removido ou com permissões alteradas).
    let user_req_payload = serde_json::json!({ "id": user_id });
    let user_req = montar_envelope_request(
        tenant_opt.unwrap_or_else(Uuid::nil),
        traceparent,
        "GetUserIdentity",
        &user_req_payload,
    );

    // Busca informações de escopo/permissão do usuário
    let verify_resp = deps
        .pg
        .call(user_req, Duration::from_secs(5))
        .await
        .map_err(|e| {
            AppError::Database(format!(
                "falha ao resolver identidade para refresh: {:?}",
                e
            ))
        })?;

    // Falha fechada: sem identidade autoritativa (ex.: usuário removido) não se emite
    // token novo — jamais conceder escopos de fallback a uma sessão não confirmada.
    // O tipo do erro é preservado: "banco indisponível" não pode chegar ao cliente
    // como "sessão inválida", que o manda para a tela de login.
    if verify_resp.kind != MessageKind::Reply as i32 {
        return Err(verify_resp
            .error
            .map(|e| AppError::from_envelope(&e))
            .unwrap_or_else(|| AppError::Auth("sessão inválida".to_string())));
    }
    let user_info: serde_json::Value = serde_json::from_slice(&verify_resp.payload)
        .map_err(|e| AppError::Internal(format!("erro ao desserializar identidade: {e}")))?;

    // Se o usuário foi desativado no meio tempo, bloquear a rotação (default fechado).
    let is_active = user_info
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !is_active {
        return Err(AppError::Auth("usuário desativado".to_string()));
    }

    // Fonte da verdade sobre superusuário é a identidade, não o tenant do refresh.
    let is_superuser = user_info
        .get("is_superuser")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Espelha a regra do login: usuário comum sem tenant associado não recebe token.
    if !is_superuser && tenant_opt.is_none() {
        return Err(AppError::Auth("usuário sem tenant associado".to_string()));
    }

    // As permissões vêm do vínculo ATUAL; se ele aponta para outro tenant, valeriam
    // no tenant errado. O usuário entra de novo e recebe a sessão do tenant certo.
    let tenant_do_vinculo = user_info
        .get("tenant_id")
        .and_then(|v| v.as_str())
        .and_then(|t| Uuid::parse_str(t).ok());
    if !is_superuser && tenant_do_vinculo != tenant_opt {
        return Err(AppError::Auth(
            "sessão de um tenant diferente do vínculo atual".to_string(),
        ));
    }

    let scopes = derivar_escopos_refresh(is_superuser, &user_info);

    // 3. Gerar novo par de tokens
    let agora = chrono::Utc::now().timestamp() as usize;
    let new_jti = Uuid::now_v7().to_string();

    let claims = Claims {
        sub: user_id.to_string(),
        tenant_id: tenant_opt.map(|t| t.to_string()).unwrap_or_default(),
        scopes,
        is_superuser,
        jti: new_jti,
        iat: agora,
        exp: agora + deps.access_ttl_s as usize,
    };

    let access_token = jwt::gerar_access_token(&claims)?;
    let new_refresh_token = gerar_refresh_token();
    let new_refresh_hash = hash_refresh_token(&new_refresh_token);

    // 4. Salvar o novo refresh token na mesma família, antes de gastar o atual. Se o
    // passo 5 falhar, este registro fica órfão até o TTL: o token nunca saiu daqui.
    let store_payload = serde_json::json!({
        "token_hash": new_refresh_hash,
        "user_id": user_id,
        "family_id": family_id,
        "ttl": deps.refresh_ttl_s,
    });

    let store_req = montar_envelope_request(
        tenant_opt.unwrap_or_else(Uuid::nil),
        traceparent,
        "StoreRefreshToken",
        &store_payload,
    );

    let store_resp = deps
        .redis
        .call(store_req, Duration::from_secs(5))
        .await
        .map_err(|e| {
            AppError::Cache(format!("RPC StoreRefreshToken falhou no refresh: {:?}", e))
        })?;

    if store_resp.kind == MessageKind::Error as i32 {
        return Err(store_resp
            .error
            .map(|e| AppError::from_envelope(&e))
            .unwrap_or_else(|| AppError::Cache("falha ao salvar novo refresh token".to_string())));
    }

    // 5. Gastar o token atual. É esta marcação que garante o uso único: se outra
    // renovação o gastou desde o passo 2, a família cai (com o token do passo 4) e
    // o reuso é relatado; se a família foi revogada no meio, a sessão acabou.
    chamar_refresh_store(deps, traceparent, "ValidateAndRotate", &refresh_hash).await?;

    tracing::info!(user_id, is_superuser, family_id = %family_id, "refresh rotacionado com sucesso");

    Ok(serde_json::json!({
        "access_token": access_token,
        "refresh_token": new_refresh_token,
        "expires_in": deps.access_ttl_s,
    }))
}

/// Chama uma RPC do `data_redis` que recebe o hash do refresh e devolve o registro.
///
/// O data_redis sinaliza reuso de refresh rotacionado com o marcador estável
/// "token_reuse_detected" (AppError::Auth). A runtime_api detecta esse marcador
/// e publica o evento de segurança `token_reuse_detected` no security:stream.
async fn chamar_refresh_store(
    deps: &crate::auth::login::AuthDeps,
    traceparent: &str,
    metodo: &str,
    refresh_hash: &str,
) -> Result<serde_json::Value, AppError> {
    // Refresh token é tratado no escopo global (Uuid::nil()).
    let req = montar_envelope_request(
        Uuid::nil(),
        traceparent,
        metodo,
        &serde_json::json!({ "token_hash": refresh_hash }),
    );
    let resp = deps
        .redis
        .call(req, Duration::from_secs(5))
        .await
        // "indisponível" é o que classifica como falha passageira (CACHE_UNAVAILABLE):
        // sem a palavra, o log diz que faltou uma chave (CACHE_KEY_NOT_FOUND).
        .map_err(|e| AppError::Cache(format!("cache indisponível: RPC {metodo} falhou: {e:?}")))?;

    if resp.kind == MessageKind::Error as i32 {
        if let Some(ref e) = resp.error {
            if e.message.contains(REUSE_MARKER) {
                return Err(AppError::Auth(REUSE_MARKER.to_string()));
            }
        }
        return Err(resp
            .error
            .map(|e| AppError::from_envelope(&e))
            .unwrap_or_else(|| AppError::Auth("sessão expirada ou inválida".to_string())));
    }

    serde_json::from_slice(&resp.payload)
        .map_err(|e| AppError::Internal(format!("erro ao desserializar registro do refresh: {e}")))
}

/// Helper local para derivar escopos no refresh.
/// Delega para a mesma regra do login.
///
/// **Antes divergia, e a divergência era um defeito silencioso.** Esta função
/// tinha fallback próprio — `["atendimentos:read", "clientes:write"]`, sem
/// `atendimentos:write` e sem tratar `role` — e só reconhecia
/// `module_permissions` como array. O efeito: um admin sem `module_permissions`
/// explícito **perdia `tenant:admin` e a escrita ao renovar o token**. A sessão
/// ia degradando sozinha, e o sintoma ("de repente não consigo mais") não
/// apontava para o refresh.
///
/// Renovar um token não é lugar de decidir permissão de forma diferente de
/// emiti-lo: a regra é uma só, e mora no login.
fn derivar_escopos_refresh(is_superuser: bool, user_info: &serde_json::Value) -> Vec<String> {
    crate::auth::login::derivar_escopos(is_superuser, user_info).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_marker_e_o_texto_estavel_esperado_pela_runtime_api() {
        // A runtime_api casa este marcador literalmente no texto do erro (ver
        // doc-comment da constante); mudar o valor quebraria a detecção de
        // reuso de refresh token sem aviso de compilação.
        assert_eq!(REUSE_MARKER, "token_reuse_detected");
    }

    #[test]
    fn derivar_escopos_refresh_superusuario_ignora_module_permissions() {
        let info = serde_json::json!({ "module_permissions": ["clientes:write"] });
        assert_eq!(derivar_escopos_refresh(true, &info), vec!["*".to_string()]);
    }

    #[test]
    fn derivar_escopos_refresh_usa_module_permissions_quando_e_array() {
        let info = serde_json::json!({
            "module_permissions": ["atendimentos:read", "tenant:admin"],
        });
        assert_eq!(
            derivar_escopos_refresh(false, &info),
            vec!["atendimentos:read".to_string(), "tenant:admin".to_string()]
        );
    }

    #[test]
    fn derivar_escopos_refresh_sem_module_permissions_usa_o_mesmo_fallback_do_login() {
        // Antes esta variante tinha fallback próprio, sem `atendimentos:write`.
        let info = serde_json::json!({});
        assert_eq!(
            derivar_escopos_refresh(false, &info),
            vec![
                "atendimentos:read".to_string(),
                "atendimentos:write".to_string(),
                "clientes:write".to_string(),
            ]
        );
    }

    #[test]
    fn derivar_escopos_refresh_reconhece_module_permissions_como_objeto() {
        // Antes só array era reconhecido, e um objeto de flags caía no fallback:
        // quem tinha permissão gravada como objeto perdia o que tinha ao renovar.
        let info = serde_json::json!({
            "module_permissions": { "tenant:admin": true },
        });
        assert_eq!(
            derivar_escopos_refresh(false, &info),
            vec!["tenant:admin".to_string()]
        );
    }

    /// O defeito que a unificação corrige, dito de forma direta.
    #[test]
    fn admin_sem_module_permissions_nao_perde_tenant_admin_ao_renovar() {
        let info = serde_json::json!({ "role": "admin" });
        let escopos = derivar_escopos_refresh(false, &info);
        assert!(
            escopos.contains(&"tenant:admin".to_string()),
            "renovar o token rebaixava o admin: {escopos:?}"
        );
    }
}
