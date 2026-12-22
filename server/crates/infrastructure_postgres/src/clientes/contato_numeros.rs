//! Os números de telefone do contato (plano 47, F3).
//!
//! Uma pessoa pode ter vários números; cada conversa acontece num deles. Quem
//! procura um contato pelo telefone passa por [`achar`], que olha todos os
//! números e devolve o **id** do contato. Nada de telefone em span ou log.

use sqlx::{Postgres, Transaction};

use crate::{errors::DbError, security::RequestContext};

/// Um número achado e o contato dono dele.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NumeroAchado {
    pub contato_id: i32,
    /// `None` = contato antigo cujo telefone não está na tabela de números (o
    /// número é de outro contato, mais velho).
    pub numero_id: Option<i32>,
    /// O número como está gravado: pode diferir do procurado no nono dígito.
    pub telefone: String,
    pub principal: bool,
    pub tipo: String,
}

impl NumeroAchado {
    /// Como o número foi reconhecido, para o span `contato.resolver_numero`.
    pub fn resultado(&self) -> &'static str {
        if self.tipo == "lid" {
            "lid"
        } else if self.principal {
            "principal"
        } else {
            "secundario"
        }
    }
}

/// Trava um número do tenant até o fim da transação.
///
/// É a trava da ingestão: duas mensagens simultâneas do mesmo número não podem,
/// cada uma, não achar conversa aberta e criar a sua; e quem junta dois contatos
/// trava os números dos dois. As duas formas do celular (com e sem o nono
/// dígito) dão a mesma trava.
pub async fn travar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(
                    hashtextextended('numero:' || $1::text || ':' || telefone_chave($2), 0))",
    )
    .bind(ctx.tenant_id)
    .bind(telefone)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// O contato vivo que tem este número, principal ou não, em qualquer das formas
/// do celular. `exceto` tira um contato da busca (a edição não conflita consigo
/// mesma). `None` = o número não é de ninguém.
pub async fn achar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
    exceto: Option<i32>,
) -> Result<Option<NumeroAchado>, DbError> {
    Ok(sqlx::query_as(
        "SELECT contato_id, numero_id, telefone, principal, tipo
           FROM (SELECT t.contato_id, t.id AS numero_id, t.telefone, t.principal, t.tipo,
                        0 AS ordem
                   FROM oraculo_contato_telefone t
                   JOIN oraculo_contato c ON c.id = t.contato_id AND c.tenant_id = t.tenant_id
                  WHERE t.tenant_id = $1 AND t.excluido_em IS NULL AND c.excluido_em IS NULL
                    AND telefone_chave(t.telefone) = telefone_chave($2)
                 UNION ALL
                 SELECT c.id, NULL, c.telefone, TRUE, 'telefone', 1
                   FROM oraculo_contato c
                  WHERE c.tenant_id = $1 AND c.excluido_em IS NULL
                    AND c.telefone = ANY($3::text[])) x
          WHERE $4::int IS NULL OR contato_id <> $4
          ORDER BY ordem, (telefone = $2) DESC, contato_id
          LIMIT 1",
    )
    .bind(ctx.tenant_id)
    .bind(telefone)
    .bind(domain_whatsapp::telefone::variantes(telefone))
    .bind(exceto)
    .fetch_optional(&mut **tx)
    .await?)
}

/// Guarda o nome de perfil que veio por um número que não é o principal. O nome
/// do contato e o de perfil dele acompanham só o principal: a agenda costuma ter
/// "Ana" e "Ana Trabalho".
pub async fn registrar_nome_de_perfil(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    numero_id: i32,
    nome: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE oraculo_contato_telefone SET nome_perfil = LEFT($3, 100)
          WHERE tenant_id = $1 AND id = $2 AND nome_perfil IS DISTINCT FROM LEFT($3, 100)",
    )
    .bind(ctx.tenant_id)
    .bind(numero_id)
    .bind(nome)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Trava todos os números destes contatos, e mais os `extras`, sempre na mesma
/// ordem (a da chave), para duas operações não se travarem uma à outra. Depois
/// dela nenhuma mensagem desses números abre conversa até o fim da transação.
pub async fn travar_dos_contatos(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contatos: &[i32],
    extras: &[String],
) -> Result<(), DbError> {
    let numeros: Vec<String> = sqlx::query_scalar(
        "SELECT MIN(n.telefone)
           FROM (SELECT t.telefone::text AS telefone FROM oraculo_contato_telefone t
                  WHERE t.tenant_id = $1 AND t.contato_id = ANY($2::int[])
                    AND t.excluido_em IS NULL
                 UNION ALL
                 SELECT c.telefone::text FROM oraculo_contato c
                  WHERE c.tenant_id = $1 AND c.id = ANY($2::int[])
                 UNION ALL
                 SELECT unnest($3::text[])) n
          WHERE COALESCE(n.telefone, '') <> ''
          GROUP BY telefone_chave(n.telefone)
          ORDER BY telefone_chave(n.telefone)",
    )
    .bind(ctx.tenant_id)
    .bind(contatos)
    .bind(extras)
    .fetch_all(&mut **tx)
    .await?;
    for telefone in numeros {
        travar(tx, ctx, &telefone).await?;
    }
    Ok(())
}

/// Trava o número principal do contato e o devolve, relido depois da trava: se
/// ele mudou enquanto se esperava, trava o novo também. `None` = contato sem
/// telefone. Contato excluído ou de outro tenant é `NotFound`: os dois
/// respondem igual.
pub async fn travar_principal(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Option<String>, DbError> {
    let mut atual = principal(tx, ctx, contato_id).await?;
    while let Some(telefone) = atual {
        travar(tx, ctx, &telefone).await?;
        let relido = principal(tx, ctx, contato_id).await?;
        if relido.as_deref() == Some(telefone.as_str()) {
            return Ok(relido);
        }
        atual = relido;
    }
    Ok(None)
}

async fn principal(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar::<_, Option<String>>(
        "SELECT NULLIF(telefone, '') FROM oraculo_contato
          WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DbError::NotFound)?)
}

/// O telefone já conhecido de um LID: o provedor mandou os dois juntos alguma
/// vez. `None` = nunca mandou.
pub async fn telefone_do_lid(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    lid: &str,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT jid FROM whatsapp_contact
          WHERE tenant_id = $1 AND lid = $2 AND jid <> $2 AND jid ~ '^[0-9]{8,15}$'
          ORDER BY updated_at DESC, id DESC
          LIMIT 1",
    )
    .bind(ctx.tenant_id)
    .bind(lid)
    .fetch_optional(&mut **tx)
    .await?)
}

/// Marca que o "número" gravado é só um LID. `true` quando a marca é nova.
pub async fn marcar_lid(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    lid: &str,
) -> Result<bool, DbError> {
    let r = sqlx::query(
        "UPDATE oraculo_contato_telefone SET tipo = 'lid'
          WHERE tenant_id = $1 AND contato_id = $2 AND telefone = $3
            AND excluido_em IS NULL AND tipo <> 'lid'",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(lid)
    .execute(&mut **tx)
    .await?;
    Ok(r.rows_affected() > 0)
}
