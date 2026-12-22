use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::errors::RedisError;
use crate::keys;

/// Registro de um refresh token guardado no Redis (indexado pelo hash do token).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RegistroRefresh {
    pub user_id: i32,
    /// `None` para superusuários (sem tenant) ou enquanto o tenant não foi resolvido.
    pub tenant_id: Option<Uuid>,
    /// Identifica a família de rotação (todos os tokens derivados de um mesmo login).
    pub family_id: String,
    /// Marcado `true` quando o token já foi usado para rotacionar. Um segundo uso indica
    /// reuso (possível roubo) e dispara a revogação da família inteira.
    pub rotacionado: bool,
}

/// Store de refresh tokens com rotação e detecção de reuso por família.
///
/// O caller é responsável por gerar o token aleatório e por passar apenas o seu **hash**
/// (ex.: SHA-256) — o token em claro nunca deve tocar o Redis.
pub struct RefreshTokenStore {
    con: ConnectionManager,
}

impl RefreshTokenStore {
    pub fn new(con: ConnectionManager) -> Self {
        Self { con }
    }

    /// Armazena um novo refresh token (hash) e o associa à sua família, com TTL.
    // `token_hash` é omitido do span: é material de credencial, nunca deve ir para o log.
    #[tracing::instrument(
        skip(self, token_hash),
        fields(user_id, tenant_id = ?tenant_id, family_id = %family_id, ttl_segundos),
        err
    )]
    pub async fn armazenar(
        &mut self,
        token_hash: &str,
        user_id: i32,
        tenant_id: Option<Uuid>,
        family_id: &str,
        ttl_segundos: u64,
    ) -> Result<(), RedisError> {
        let registro = RegistroRefresh {
            user_id,
            tenant_id,
            family_id: family_id.to_string(),
            rotacionado: false,
        };
        let valor = serde_json::to_string(&registro)?;
        let _: () = redis::cmd("SET")
            .arg(keys::chave_refresh(token_hash))
            .arg(valor)
            .arg("EX")
            .arg(ttl_segundos)
            .query_async(&mut self.con)
            .await?;

        // Indexa o token na família e renova o TTL do conjunto.
        let chave_fam = keys::chave_refresh_familia(family_id);
        let _: i64 = self.con.sadd(&chave_fam, token_hash).await?;
        let _: bool = self.con.expire(&chave_fam, ttl_segundos as i64).await?;

        // E a família no usuário, para "encerrar todas as sessões" (N11 E8).
        // O TTL acompanha o token mais novo: a família mais longeva do usuário
        // nunca vive mais que o próprio conjunto.
        let chave_usr = keys::chave_refresh_usuario(user_id);
        let _: i64 = self.con.sadd(&chave_usr, family_id).await?;
        let _: bool = self.con.expire(&chave_usr, ttl_segundos as i64).await?;
        Ok(())
    }

    /// Revoga todas as famílias de refresh de um usuário (troca de senha).
    ///
    /// Devolve quantas famílias caíram. Sessões criadas antes do índice por
    /// usuário existir não aparecem aqui — expiram sozinhas no TTL do refresh.
    #[tracing::instrument(skip(self), err)]
    pub async fn revogar_todas_do_usuario(&mut self, user_id: i32) -> Result<usize, RedisError> {
        let chave_usr = keys::chave_refresh_usuario(user_id);
        let familias: Vec<String> = self.con.smembers(&chave_usr).await?;
        for familia in &familias {
            self.revogar_familia(familia).await?;
        }
        let _: i64 = self.con.del(&chave_usr).await?;
        Ok(familias.len())
    }

    /// Lê o registro do token **sem gastá-lo**, para o caller confirmar o usuário
    /// antes de chamar [`Self::validar_e_rotacionar`].
    ///
    /// A detecção de reuso é a mesma da rotação: apresentar um token já gastado
    /// revoga a família aqui também, sem esperar o segundo passo.
    ///
    /// - `NotFound`: token inexistente/expirado/revogado.
    /// - `TokenReuse`: token já rotacionado → a família inteira é revogada antes de retornar.
    #[tracing::instrument(skip(self, token_hash))]
    pub async fn inspecionar(&mut self, token_hash: &str) -> Result<RegistroRefresh, RedisError> {
        let chave = keys::chave_refresh(token_hash);
        let valor: Option<String> = self.con.get(&chave).await?;
        let Some(serializado) = valor else {
            tracing::debug!("refresh token inexistente, expirado ou já revogado");
            return Err(RedisError::NotFound);
        };
        self.recusar_reuso(serde_json::from_str(&serializado)?)
            .await
    }

    /// Devolve o registro se o token ainda não foi gasto; se foi, revoga a família.
    async fn recusar_reuso(
        &mut self,
        registro: RegistroRefresh,
    ) -> Result<RegistroRefresh, RedisError> {
        if registro.rotacionado {
            // Evento de segurança: reuso de token rotacionado indica possível roubo.
            tracing::warn!(
                user_id = registro.user_id,
                tenant_id = ?registro.tenant_id,
                family_id = %registro.family_id,
                "reuso de refresh token detectado — revogando a família inteira"
            );
            self.revogar_familia(&registro.family_id).await?;
            return Err(RedisError::TokenReuse);
        }

        Ok(registro)
    }

    /// Valida e marca o token como rotacionado (uso único). Retorna o registro original
    /// (com `rotacionado = false`) para que o caller emita um novo par mantendo a família.
    ///
    /// - `NotFound`: token inexistente/expirado/revogado.
    /// - `TokenReuse`: token já rotacionado → a família inteira é revogada antes de retornar.
    #[tracing::instrument(skip(self, token_hash))]
    pub async fn validar_e_rotacionar(
        &mut self,
        token_hash: &str,
    ) -> Result<RegistroRefresh, RedisError> {
        let registro = self.inspecionar(token_hash).await?;

        // Marca como rotacionado preservando o TTL restante (KEEPTTL), para que um
        // reuso futuro seja detectável até a expiração natural. O `GET` devolve o
        // valor anterior na mesma operação: entre duas renovações simultâneas do
        // mesmo token, só uma o encontra por gastar. O `XX` impede recriar, sem
        // TTL, um token revogado desde a leitura.
        let mut atualizado = registro.clone();
        atualizado.rotacionado = true;
        let valor_atualizado = serde_json::to_string(&atualizado)?;
        let anterior: Option<String> = redis::cmd("SET")
            .arg(keys::chave_refresh(token_hash))
            .arg(valor_atualizado)
            .arg("XX")
            .arg("GET")
            .arg("KEEPTTL")
            .query_async(&mut self.con)
            .await?;
        let Some(anterior) = anterior else {
            tracing::debug!("refresh token revogado durante a rotação");
            return Err(RedisError::NotFound);
        };
        self.recusar_reuso(serde_json::from_str(&anterior)?).await
    }

    /// Revoga um refresh token específico (remove o registro).
    #[tracing::instrument(skip(self, token_hash), err)]
    pub async fn revogar(&mut self, token_hash: &str) -> Result<(), RedisError> {
        let _: i64 = self.con.del(keys::chave_refresh(token_hash)).await?;
        Ok(())
    }

    /// Revoga todos os refresh tokens de uma família (logout global / resposta a reuso).
    #[tracing::instrument(skip(self), fields(family_id = %family_id), err)]
    pub async fn revogar_familia(&mut self, family_id: &str) -> Result<(), RedisError> {
        let chave_fam = keys::chave_refresh_familia(family_id);
        let membros: Vec<String> = self.con.smembers(&chave_fam).await?;
        if !membros.is_empty() {
            // Constrói o vetor de chaves e deleta tudo num único DEL variádico.
            let chaves: Vec<String> = membros.iter().map(|h| keys::chave_refresh(h)).collect();
            let _: i64 = self.con.del(&chaves).await?; // DEL k1 k2 k3 ...
        }
        let _: i64 = self.con.del(&chave_fam).await?;
        tracing::info!(
            tokens_revogados = membros.len(),
            "família de refresh tokens revogada"
        );
        Ok(())
    }
}

/// Blocklist de access tokens (JWT) revogados, indexada pelo `jti`.
pub struct TokenBlocklist {
    con: ConnectionManager,
}

impl TokenBlocklist {
    pub fn new(con: ConnectionManager) -> Self {
        Self { con }
    }

    /// Bloqueia um `jti` por `ttl_segundos` (deve ser o tempo restante de vida do access token).
    // `jti` identifica um token específico; é omitido do span por prudência.
    #[tracing::instrument(skip(self, jti), fields(ttl_segundos), err)]
    pub async fn bloquear(&mut self, jti: &str, ttl_segundos: u64) -> Result<(), RedisError> {
        let _: () = redis::cmd("SET")
            .arg(keys::chave_blocklist(jti))
            .arg("1")
            .arg("EX")
            .arg(ttl_segundos)
            .query_async(&mut self.con)
            .await?;
        Ok(())
    }

    /// Indica se o `jti` está na blocklist.
    #[tracing::instrument(level = "debug", skip(self, jti), err)]
    pub async fn esta_bloqueado(&mut self, jti: &str) -> Result<bool, RedisError> {
        let existe: bool = self.con.exists(keys::chave_blocklist(jti)).await?;
        Ok(existe)
    }
}

/// Registra uma tentativa sob uma chave já montada e devolve o total acumulado na
/// janela corrente. INCR + EXPIRE: a primeira tentativa da janela define a
/// expiração; as demais apenas incrementam. N4.4: núcleo compartilhado por
/// `registrar_tentativa_login` (login) e `registrar_tentativa_recurso` (rate
/// limiting amplo — webhook, rotas quentes do runtime_api).
#[tracing::instrument(skip(con, chave), fields(janela_segundos), err)]
async fn registrar_tentativa(
    con: &mut ConnectionManager,
    chave: &str,
    janela_segundos: u64,
) -> Result<u64, RedisError> {
    let total: u64 = con.incr(chave, 1).await?;
    if total == 1 {
        let _: bool = con.expire(chave, janela_segundos as i64).await?;
    }
    Ok(total)
}

/// Registra uma tentativa de login e devolve o total acumulado na janela corrente.
///
/// Implementa o rate limiting do login (doc 09 §6.5). O caller compara o total
/// devolvido com o limite configurado (`AUTH_LOGIN_RATE_LIMIT`).
// `id_hash` é o hash do identificador (ex.: SHA-256 do e-mail) — nunca o valor em claro.
pub async fn registrar_tentativa_login(
    con: &mut ConnectionManager,
    id_hash: &str,
    janela_segundos: u64,
) -> Result<u64, RedisError> {
    let chave = keys::chave_rate_limit_login(id_hash);
    registrar_tentativa(con, &chave, janela_segundos).await
}

/// Registra uma tentativa de um recurso genérico (N4.4 — rate limiting amplo:
/// webhook por instância/tenant, rotas quentes do `runtime_api`) e devolve o total
/// acumulado na janela corrente. `id` deve ser um identificador opaco (ex.:
/// `"{tenant_id}:{instance_id}"`) — nunca PII em claro.
pub async fn registrar_tentativa_recurso(
    con: &mut ConnectionManager,
    recurso: &str,
    id: &str,
    janela_segundos: u64,
) -> Result<u64, RedisError> {
    let chave = keys::chave_rate_limit(recurso, id);
    registrar_tentativa(con, &chave, janela_segundos).await
}
