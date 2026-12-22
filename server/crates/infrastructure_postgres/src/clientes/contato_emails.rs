//! Os e-mails do contato (plano 47, F1). A coluna `oraculo_contato.email` é o
//! espelho do principal, mantida por gatilho (migração M1): aqui só se escreve
//! na tabela. Nenhuma função loga o endereço.

use sqlx::{Postgres, Transaction};

use crate::{errors::DbError, security::RequestContext};

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct EmailDoContato {
    pub id: i32,
    pub email: String,
    pub rotulo: String,
    pub principal: bool,
    pub pela_ia: bool,
}

/// Como terminou uma mudança nos e-mails de um contato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoEmail {
    /// Feito; `email_id` é a linha criada, alterada ou removida.
    Feito {
        email_id: i32,
    },
    /// O contato ou o e-mail não existe neste tenant.
    NaoEncontrado,
    /// O contato já tem este endereço.
    Repetido,
    AcimaDoTeto,
}

/// O que mudar num e-mail. `None` = não mexe.
#[derive(Debug, Clone, Default)]
pub struct EdicaoEmail {
    pub email: Option<String>,
    pub rotulo: Option<String>,
    /// Só `true` tem efeito: deixar de ser principal é outro passar a ser.
    pub principal: bool,
}

/// Trava a linha do contato: duas mudanças simultâneas nos e-mails da mesma
/// pessoa se resolvem uma depois da outra (o teto e o principal valem).
pub(super) async fn travar_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<bool, DbError> {
    let achado: Option<(i32,)> = sqlx::query_as(
        "SELECT id FROM oraculo_contato
          WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
          FOR UPDATE",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(achado.is_some())
}

#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn listar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Vec<EmailDoContato>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "clientes:write", "tenant:admin"])?;
    Ok(sqlx::query_as(
        "SELECT id, email, rotulo, principal, pela_ia
           FROM oraculo_contato_email
          WHERE tenant_id = $1 AND contato_id = $2
          ORDER BY principal DESC, id",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_all(&mut **tx)
    .await?)
}

/// O principal atual deixa de ser (o índice único parcial não é adiável: sai o
/// antigo antes de entrar o novo).
async fn rebaixar_principal(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE oraculo_contato_email SET principal = FALSE
          WHERE tenant_id = $1 AND contato_id = $2 AND principal",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// `true` quando o contato já tem o endereço em outra linha (sem olhar caixa).
async fn repetido(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    email: &str,
    exceto: i32,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM oraculo_contato_email
          WHERE tenant_id = $1 AND contato_id = $2 AND lower(email) = lower($3) AND id <> $4)",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(email)
    .bind(exceto)
    .fetch_one(&mut **tx)
    .await?)
}

/// Acrescenta um e-mail. O primeiro do contato é sempre o principal.
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn adicionar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    email: &str,
    rotulo: &str,
    principal: bool,
) -> Result<DesfechoEmail, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    if !travar_contato(tx, ctx, contato_id).await? {
        return Ok(DesfechoEmail::NaoEncontrado);
    }
    if repetido(tx, ctx, contato_id, email, 0).await? {
        return Ok(DesfechoEmail::Repetido);
    }
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oraculo_contato_email WHERE tenant_id = $1 AND contato_id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_one(&mut **tx)
    .await?;
    if total >= domain_contatos::email::TETO_EMAILS {
        return Ok(DesfechoEmail::AcimaDoTeto);
    }
    let principal = principal || total == 0;
    if principal {
        rebaixar_principal(tx, ctx, contato_id).await?;
    }
    let email_id: i32 = sqlx::query_scalar(
        "INSERT INTO oraculo_contato_email (tenant_id, contato_id, email, rotulo, principal)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(email)
    .bind(rotulo)
    .bind(principal)
    .fetch_one(&mut **tx)
    .await
    .map_err(DbError::from_sqlx_unique)?;
    Ok(DesfechoEmail::Feito { email_id })
}

/// Corrige endereço ou rótulo, ou torna principal. Corrigir o endereço tira a
/// marca de "preenchido pela IA".
#[tracing::instrument(skip_all, fields(contato_id = contato_id, email_id = email_id))]
pub async fn atualizar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    email_id: i32,
    edicao: &EdicaoEmail,
) -> Result<DesfechoEmail, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    if !travar_contato(tx, ctx, contato_id).await? {
        return Ok(DesfechoEmail::NaoEncontrado);
    }
    let atual = listar(tx, ctx, contato_id)
        .await?
        .into_iter()
        .find(|e| e.id == email_id);
    let Some(atual) = atual else {
        return Ok(DesfechoEmail::NaoEncontrado);
    };
    if let Some(novo) = edicao.email.as_deref() {
        if repetido(tx, ctx, contato_id, novo, email_id).await? {
            return Ok(DesfechoEmail::Repetido);
        }
    }
    let promover = edicao.principal && !atual.principal;
    if promover {
        rebaixar_principal(tx, ctx, contato_id).await?;
    }
    sqlx::query(
        "UPDATE oraculo_contato_email
            SET pela_ia   = pela_ia AND COALESCE($4::text, email) = email,
                email     = COALESCE($4::text, email),
                rotulo    = COALESCE($5::text, rotulo),
                principal = principal OR $6
          WHERE tenant_id = $1 AND contato_id = $2 AND id = $3",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(email_id)
    .bind(edicao.email.as_deref())
    .bind(edicao.rotulo.as_deref())
    .bind(promover)
    .execute(&mut **tx)
    .await
    .map_err(DbError::from_sqlx_unique)?;
    Ok(DesfechoEmail::Feito { email_id })
}

/// Remove um e-mail. Se era o principal, o mais antigo dos outros assume.
#[tracing::instrument(skip_all, fields(contato_id = contato_id, email_id = email_id))]
pub async fn remover(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    email_id: i32,
) -> Result<DesfechoEmail, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    if !travar_contato(tx, ctx, contato_id).await? {
        return Ok(DesfechoEmail::NaoEncontrado);
    }
    let era_principal: Option<(bool,)> = sqlx::query_as(
        "DELETE FROM oraculo_contato_email
          WHERE tenant_id = $1 AND contato_id = $2 AND id = $3
      RETURNING principal",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(email_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((era_principal,)) = era_principal else {
        return Ok(DesfechoEmail::NaoEncontrado);
    };
    if era_principal {
        sqlx::query(
            "UPDATE oraculo_contato_email SET principal = TRUE
              WHERE id = (SELECT id FROM oraculo_contato_email
                           WHERE tenant_id = $1 AND contato_id = $2
                           ORDER BY id LIMIT 1)
                AND tenant_id = $1",
        )
        .bind(ctx.tenant_id)
        .bind(contato_id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(DesfechoEmail::Feito { email_id })
}

/// E-mail lido da conversa quando o contato já tem outro: entra como
/// secundário, com a marca da IA. `true` = entrou (não era repetido nem
/// passou do teto).
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn acrescentar_pela_ia(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    email: &str,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    if !travar_contato(tx, ctx, contato_id).await? {
        return Ok(false);
    }
    let feitas = sqlx::query(
        "INSERT INTO oraculo_contato_email (tenant_id, contato_id, email, rotulo, pela_ia)
         SELECT $1, $2, $3, 'outro', TRUE
          WHERE (SELECT COUNT(*) FROM oraculo_contato_email
                  WHERE tenant_id = $1 AND contato_id = $2) < $4
         ON CONFLICT (contato_id, lower(email)) DO NOTHING",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(email)
    .bind(domain_contatos::email::TETO_EMAILS)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(feitas > 0)
}
