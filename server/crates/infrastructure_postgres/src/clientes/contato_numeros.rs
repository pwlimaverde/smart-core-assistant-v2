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
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT NULLIF(telefone, '') FROM oraculo_contato
          WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DbError::NotFound)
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

/// O telefone por trás de um "número" que é, na verdade, o LID de alguém já
/// conhecido e que nenhum contato tem como telefone. É a barreira de entrada:
/// sem ela, o identificador do WhatsApp viraria um segundo contato da mesma
/// pessoa.
///
/// Só vale a igualdade exata com um LID que o provedor mandou junto do telefone.
/// O tamanho não decide nada: há telefone estrangeiro com até 15 dígitos.
pub async fn telefone_por_tras(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    numero: &str,
) -> Result<Option<String>, DbError> {
    let Some(telefone) = telefone_do_lid(tx, ctx, numero).await? else {
        return Ok(None);
    };
    let de_contato = achar(tx, ctx, numero, None)
        .await?
        .is_some_and(|n| n.tipo != "lid");
    Ok((!de_contato).then_some(telefone))
}

/// Recusa, no cadastro à mão, o LID de alguém já conhecido: quem digitou copiou
/// o identificador no lugar do telefone. O número que um contato já tem passa,
/// para a ficha antiga continuar editável.
pub async fn exigir_que_nao_seja_lid(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    numero: &str,
) -> Result<(), DbError> {
    if telefone_do_lid(tx, ctx, numero).await?.is_some()
        && achar(tx, ctx, numero, None).await?.is_none()
    {
        return Err(DbError::TelefoneInvalido(
            domain_whatsapp::telefone::ErroTelefone::Lid,
        ));
    }
    Ok(())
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

/// Um número como a tela o mostra.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct NumeroDoContato {
    pub id: i32,
    pub telefone: String,
    pub rotulo: String,
    pub principal: bool,
    pub tipo: String,
    pub na_lista_branca: bool,
}

/// Como terminou uma mudança nos números de um contato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoNumero {
    /// Feito; `numero_id` é a linha criada, alterada ou removida.
    Feito {
        numero_id: i32,
    },
    /// O contato ou o número não existe neste tenant.
    NaoEncontrado,
    /// O contato já tem este número, em qualquer das formas do celular.
    Repetido,
    /// O número é de outro contato. O nome é para a tela, nunca para log.
    DeOutroContato {
        contato_id: i32,
        nome: String,
    },
    AcimaDoTeto,
    /// Só um telefone reconhecido pode ser o principal.
    NaoReconhecido,
    /// Há conversa neste número: removê-lo a deixaria sem destino.
    ComConversa {
        conversas: i64,
    },
    /// O contato ficaria sem número nenhum.
    Unico,
}

/// Os números vivos do contato, o principal primeiro.
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn listar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Vec<NumeroDoContato>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "clientes:write", "tenant:admin"])?;
    Ok(sqlx::query_as(concat!(
        "SELECT t.id, t.telefone, t.rotulo, t.principal, t.tipo, ",
        crate::numero_na_lista_branca!("t.telefone"),
        " AS na_lista_branca
           FROM oraculo_contato_telefone t
           JOIN oraculo_contato c ON c.id = t.contato_id AND c.tenant_id = t.tenant_id
          WHERE t.tenant_id = $1 AND t.contato_id = $2 AND t.excluido_em IS NULL
          ORDER BY t.principal DESC, t.id"
    ))
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_all(&mut **tx)
    .await?)
}

/// Torna o número o principal. Antes, grava nas conversas antigas o número em
/// que elas aconteceram: sem isso, elas passariam a responder pelo novo. O
/// anterior sai primeiro, porque o índice único parcial não é adiável.
async fn promover(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    numero_id: i32,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE oraculo_atendimento a SET telefone_conversa = c.telefone
           FROM oraculo_contato c
          WHERE a.tenant_id = $1 AND a.contato_id = $2 AND a.telefone_conversa IS NULL
            AND c.tenant_id = a.tenant_id AND c.id = a.contato_id
            AND c.telefone ~ '^[0-9]{8,15}$'",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .execute(&mut **tx)
    .await?;
    for sql in [
        "UPDATE oraculo_contato_telefone SET principal = FALSE
          WHERE tenant_id = $1 AND contato_id = $2 AND id <> $3
            AND principal AND excluido_em IS NULL",
        "UPDATE oraculo_contato_telefone SET principal = TRUE
          WHERE tenant_id = $1 AND contato_id = $2 AND id = $3 AND excluido_em IS NULL",
    ] {
        sqlx::query(sql)
            .bind(ctx.tenant_id)
            .bind(contato_id)
            .bind(numero_id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Acrescenta um número. O primeiro número reconhecido do contato é sempre o
/// principal: é o caso de quem só tinha o identificador do WhatsApp.
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn adicionar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    telefone: &str,
    rotulo: &str,
    principal: bool,
) -> Result<DesfechoNumero, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    DbError::exigir_telefone_canonico(telefone)?;
    exigir_que_nao_seja_lid(tx, ctx, telefone).await?;
    // As travas dos números antes da linha do contato: a ordem da ingestão.
    travar_dos_contatos(tx, ctx, &[contato_id], &[telefone.to_string()]).await?;
    if !super::contato_emails::travar_contato(tx, ctx, contato_id).await? {
        return Ok(DesfechoNumero::NaoEncontrado);
    }
    if let Some(dono) = achar(tx, ctx, telefone, None).await? {
        if dono.contato_id == contato_id {
            return Ok(DesfechoNumero::Repetido);
        }
        let nome: String = sqlx::query_scalar(
            "SELECT COALESCE(NULLIF(TRIM(nome_contato), ''),
                             NULLIF(TRIM(nome_perfil_whatsapp), ''), '')
               FROM oraculo_contato WHERE tenant_id = $1 AND id = $2",
        )
        .bind(ctx.tenant_id)
        .bind(dono.contato_id)
        .fetch_one(&mut **tx)
        .await?;
        return Ok(DesfechoNumero::DeOutroContato {
            contato_id: dono.contato_id,
            nome,
        });
    }
    let atuais = listar(tx, ctx, contato_id).await?;
    if atuais.len() as i64 >= domain_contatos::numero::TETO_NUMEROS {
        return Ok(DesfechoNumero::AcimaDoTeto);
    }
    let principal = principal || !atuais.iter().any(|n| n.principal && n.tipo == "telefone");
    let numero_id: i32 = sqlx::query_scalar(
        "INSERT INTO oraculo_contato_telefone
                (tenant_id, contato_id, telefone, rotulo, origem, criado_por_id)
         VALUES ($1, $2, $3, $4, 'manual', NULLIF($5, 0)) RETURNING id",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(telefone)
    .bind(rotulo)
    .bind(ctx.user_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(DbError::from_sqlx_unique)?;
    if principal {
        promover(tx, ctx, contato_id, numero_id).await?;
    }
    Ok(DesfechoNumero::Feito { numero_id })
}

/// Troca o rótulo ou torna o número o principal. O número em si não se edita:
/// acrescenta-se o certo e remove-se o errado.
#[tracing::instrument(skip_all, fields(contato_id = contato_id, numero_id = numero_id))]
pub async fn atualizar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    numero_id: i32,
    rotulo: Option<&str>,
    principal: bool,
) -> Result<DesfechoNumero, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    travar_dos_contatos(tx, ctx, &[contato_id], &[]).await?;
    if !super::contato_emails::travar_contato(tx, ctx, contato_id).await? {
        return Ok(DesfechoNumero::NaoEncontrado);
    }
    let Some(atual) = listar(tx, ctx, contato_id)
        .await?
        .into_iter()
        .find(|n| n.id == numero_id)
    else {
        return Ok(DesfechoNumero::NaoEncontrado);
    };
    if principal && atual.tipo != "telefone" {
        return Ok(DesfechoNumero::NaoReconhecido);
    }
    if let Some(rotulo) = rotulo {
        sqlx::query(
            "UPDATE oraculo_contato_telefone SET rotulo = $4
              WHERE tenant_id = $1 AND contato_id = $2 AND id = $3",
        )
        .bind(ctx.tenant_id)
        .bind(contato_id)
        .bind(numero_id)
        .bind(rotulo)
        .execute(&mut **tx)
        .await?;
    }
    if principal && !atual.principal {
        promover(tx, ctx, contato_id, numero_id).await?;
    }
    Ok(DesfechoNumero::Feito { numero_id })
}

/// Remove um número sem conversa. Se era o principal, assume o telefone mais
/// antigo dos que ficam; o último número reconhecido não sai.
#[tracing::instrument(skip_all, fields(contato_id = contato_id, numero_id = numero_id))]
pub async fn remover(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    numero_id: i32,
) -> Result<DesfechoNumero, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    travar_dos_contatos(tx, ctx, &[contato_id], &[]).await?;
    if !super::contato_emails::travar_contato(tx, ctx, contato_id).await? {
        return Ok(DesfechoNumero::NaoEncontrado);
    }
    let numeros = listar(tx, ctx, contato_id).await?;
    let Some(alvo) = numeros.iter().find(|n| n.id == numero_id) else {
        return Ok(DesfechoNumero::NaoEncontrado);
    };
    // Conta também as conversas excluídas: elas voltam se a exclusão for só do
    // cartão, e o histórico continua amarrado ao número.
    let conversas: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oraculo_atendimento a
           JOIN oraculo_contato c ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
          WHERE a.tenant_id = $1 AND a.contato_id = $2
            AND telefone_chave(COALESCE(a.telefone_conversa, c.telefone)) = telefone_chave($3)",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(&alvo.telefone)
    .fetch_one(&mut **tx)
    .await?;
    if conversas > 0 {
        return Ok(DesfechoNumero::ComConversa { conversas });
    }
    if alvo.principal {
        let Some(sucessor) = numeros
            .iter()
            .filter(|n| n.id != numero_id && n.tipo == "telefone")
            .map(|n| n.id)
            .min()
        else {
            return Ok(DesfechoNumero::Unico);
        };
        promover(tx, ctx, contato_id, sucessor).await?;
    }
    sqlx::query(
        "UPDATE oraculo_contato_telefone SET excluido_em = NOW()
          WHERE tenant_id = $1 AND contato_id = $2 AND id = $3",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(numero_id)
    .execute(&mut **tx)
    .await?;
    Ok(DesfechoNumero::Feito { numero_id })
}

/// Trava e devolve um dos números do contato, para abrir conversa por ele.
/// Contato ou número que não existe, saiu ou é de outro tenant é `NotFound`.
pub async fn travar_escolhido(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    numero_id: i32,
) -> Result<String, DbError> {
    travar_dos_contatos(tx, ctx, &[contato_id], &[]).await?;
    sqlx::query_scalar(
        "SELECT t.telefone::text FROM oraculo_contato_telefone t
           JOIN oraculo_contato c ON c.id = t.contato_id AND c.tenant_id = t.tenant_id
          WHERE t.tenant_id = $1 AND t.contato_id = $2 AND t.id = $3
            AND t.excluido_em IS NULL AND c.excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(numero_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DbError::NotFound)
}
