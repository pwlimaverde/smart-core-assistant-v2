//! A pergunta da agenda no pareamento e o estado da sincronização por
//! conexão (plano 44, B2). Nada de telefone ou nome aqui.

use sqlx::{Postgres, Transaction};

use crate::{errors::DbError, security::RequestContext};

/// O estado da agenda de uma conexão.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, serde::Serialize)]
pub struct EstadoDaAgenda {
    pub id: i32,
    /// Provedor da conexão (`evolution`, `meta_cloud`…): a borda confere a
    /// capacidade `agenda` no catálogo.
    pub provider: String,
    /// `None` = ainda não perguntado; `Some(true)` = "Sim"; `Some(false)` =
    /// "Agora não" (ou conexão anterior à pergunta).
    pub resposta: Option<bool>,
    /// Algum lote da agenda desta conexão já foi aplicado (mesmo vazio).
    pub sincronizada: bool,
}

/// O estado da agenda das conexões vivas do tenant (`id` filtra uma só).
#[tracing::instrument(skip_all)]
pub async fn estado_das_conexoes(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    id: Option<i32>,
) -> Result<Vec<EstadoDaAgenda>, DbError> {
    ctx.exigir_qualquer(&["operacional:read", "operacional:admin", "tenant:admin"])?;
    let linhas = sqlx::query_as::<_, EstadoDaAgenda>(
        r#"SELECT wi.id, COALESCE(wi.provider, 'evolution') AS provider,
                  wi.agenda_pareamento_resposta AS resposta,
                  EXISTS (SELECT 1 FROM contato_importacao ci
                           WHERE ci.tenant_id = wi.tenant_id AND ci.instance_id = wi.id
                             AND ci.origem = 'agenda_whatsapp') AS sincronizada
             FROM whatsapp_instance wi
            WHERE wi.tenant_id = $1 AND wi.excluido_em IS NULL
              AND ($2::int IS NULL OR wi.id = $2)
            ORDER BY wi.id"#,
    )
    .bind(ctx.tenant_id)
    .bind(id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(linhas)
}

/// Grava a resposta da pergunta do pareamento. A primeira resposta vale:
/// `Ok(Some(true))` = gravou; `Ok(Some(false))` = já havia resposta (nada
/// muda); `Ok(None)` = conexão inexistente, excluída ou de outro tenant.
#[tracing::instrument(skip_all, fields(instance_id = instance_id, sincronizar = sincronizar))]
pub async fn responder_pergunta(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    instance_id: i32,
    sincronizar: bool,
) -> Result<Option<bool>, DbError> {
    ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;
    let gravou = sqlx::query(
        r#"UPDATE whatsapp_instance
              SET agenda_pareamento_resposta = $3,
                  agenda_pareamento_respondida_em = NOW(),
                  agenda_pareamento_respondida_por_id = NULLIF($4, 0)
            WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
              AND agenda_pareamento_resposta IS NULL"#,
    )
    .bind(ctx.tenant_id)
    .bind(instance_id)
    .bind(sincronizar)
    .bind(ctx.user_id)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        > 0;
    if gravou {
        return Ok(Some(true));
    }
    let existe: bool = sqlx::query_scalar(
        r#"SELECT EXISTS (SELECT 1 FROM whatsapp_instance
                           WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL)"#,
    )
    .bind(ctx.tenant_id)
    .bind(instance_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(existe.then_some(false))
}
