use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::clientes::contato_numeros;
use crate::{errors::DbError, security::RequestContext};

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct WhiteList {
    pub id: i32,
    pub tenant_id: Uuid,
    pub contact_id: Option<i32>,
    pub name: String,
    pub phone_number: String,
    pub active: bool,
    pub created_at: DateTime<Utc>,
}

/// Uma entrada da lista com a foto do contato dela, para a tela "Não atender".
///
/// A foto é a do contato ligado (`contact_id`) ou, sem vínculo, a do contato
/// vivo com o mesmo telefone em qualquer forma (com ou sem o nono dígito) — a
/// mesma regra do selo da lista de contatos. `foto_perfil` é a chave do R2
/// (`contatos/…`); quem assina a URL é o `runtime_api`, como na lista de
/// contatos. Sem contato ou sem foto, os três campos vêm vazios e a tela mostra
/// as iniciais.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct EntradaComFoto {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub entrada: WhiteList,
    /// O contato de quem a foto é (o ligado ou o achado pelo telefone).
    pub foto_contato_id: Option<i32>,
    pub foto_perfil: Option<String>,
    /// Última verificação da foto no provedor: a tela pede a sincronização de
    /// quem nunca foi verificado, como a lista de contatos.
    pub foto_verificada_em: Option<DateTime<Utc>>,
}

#[async_trait]
pub trait WhiteListRepository: Send + Sync {
    async fn criar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        name: &str,
        phone_number: &str,
        contact_id: Option<i32>,
    ) -> Result<WhiteList, DbError>;

    /// Verifica se um número está na whitelist do tenant.
    async fn esta_na_lista(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        phone_number: &str,
    ) -> Result<bool, DbError>;

    async fn listar_ativas(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
    ) -> Result<Vec<WhiteList>, DbError>;

    /// P7 — a lista INTEIRA, inclusive os desligados.
    ///
    /// A tela precisa dos inativos: desligar é como se volta a atender alguém
    /// sem perder o registro de que ele já esteve fora. `listar_ativas` é da
    /// ingestão, que só se importa com quem está valendo agora. Cada entrada
    /// traz a foto do contato dela ([`EntradaComFoto`]).
    async fn listar_todas(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
    ) -> Result<Vec<EntradaComFoto>, DbError>;

    /// P7 — renomeia, corrige o número ou liga/desliga a regra.
    ///
    /// `None` no retorno = id inexistente ou de outro tenant; quem chama
    /// precisa saber para não auditar uma alteração que não houve.
    async fn atualizar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
        name: &str,
        phone_number: &str,
        active: bool,
    ) -> Result<Option<WhiteList>, DbError>;

    /// P7 — apaga a entrada de vez.
    ///
    /// Existe junto do desligar porque são coisas diferentes: desligar mantém a
    /// memória de que aquele número já foi ignorado; apagar é para o que entrou
    /// errado e não deveria constar.
    async fn remover(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<bool, DbError>;
}

pub struct PostgresWhiteListRepository;

#[async_trait]
impl WhiteListRepository for PostgresWhiteListRepository {
    #[tracing::instrument(skip_all)]
    async fn criar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        name: &str,
        phone_number: &str,
        contact_id: Option<i32>,
    ) -> Result<WhiteList, DbError> {
        ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;
        DbError::exigir_telefone_canonico(phone_number)?;
        // A-D9 (plano 44): sem contato informado, vincula ao contato que tem
        // este número (com ou sem o nono dígito).
        let contact_id = match contact_id {
            Some(id) => Some(id),
            None => contato_numeros::achar(tx, ctx, phone_number, None)
                .await?
                .map(|n| n.contato_id),
        };
        let row = sqlx::query_as!(
            WhiteList,
            r#"INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number, contact_id)
               VALUES ($1, $2, $3, $4)
               RETURNING id, tenant_id, contact_id, name, phone_number, active, created_at"#,
            ctx.tenant_id,
            name,
            phone_number,
            contact_id
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(DbError::from_sqlx_unique)?;
        Ok(row)
    }

    #[tracing::instrument(skip_all)]
    async fn esta_na_lista(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        phone_number: &str,
    ) -> Result<bool, DbError> {
        // F0: o número ignorado foi digitado (com o nono dígito) e o remetente
        // chega pelo JID (muitas vezes sem ele); as variantes casam os dois.
        let count: i64 = sqlx::query_scalar(
            r#"SELECT COUNT(*) FROM whatsapp_whitelist
               WHERE tenant_id = $1 AND phone_number = ANY($2::text[]) AND active = true"#,
        )
        .bind(ctx.tenant_id)
        .bind(domain_whatsapp::telefone::variantes(phone_number))
        .fetch_one(&mut **tx)
        .await?;
        Ok(count > 0)
    }

    #[tracing::instrument(skip_all)]
    async fn listar_ativas(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
    ) -> Result<Vec<WhiteList>, DbError> {
        let rows = sqlx::query_as!(
            WhiteList,
            r#"SELECT id, tenant_id, contact_id, name, phone_number, active, created_at
               FROM whatsapp_whitelist
               WHERE tenant_id = $1 AND active = true
               ORDER BY name"#,
            ctx.tenant_id
        )
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows)
    }

    // As três consultas abaixo são sem macro (`query_as::<_, T>`) de propósito:
    // consulta nova não está no cache `.sqlx`, e o build offline da CI quebra no
    // `cargo check` antes de qualquer teste rodar.

    #[tracing::instrument(skip_all)]
    async fn listar_todas(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
    ) -> Result<Vec<EntradaComFoto>, DbError> {
        ctx.exigir_qualquer(&["operacional:read", "operacional:admin", "tenant:admin"])?;
        // A foto vem do contato ligado; sem vínculo, do contato vivo com o
        // mesmo telefone (ou a variante do nono dígito). `LEFT JOIN LATERAL`
        // com `LIMIT 1`: no máximo um contato por entrada, o ligado primeiro.
        let rows = sqlx::query_as::<_, EntradaComFoto>(
            r#"SELECT w.id, w.tenant_id, w.contact_id, w.name, w.phone_number,
                      w.active, w.created_at,
                      f.id AS foto_contato_id, f.foto_perfil, f.foto_verificada_em
                 FROM whatsapp_whitelist w
                 LEFT JOIN LATERAL (
                      SELECT c.id, c.foto_perfil, c.foto_verificada_em
                        FROM oraculo_contato c
                       WHERE c.tenant_id = w.tenant_id
                         AND c.excluido_em IS NULL
                         AND (c.id = w.contact_id
                              OR c.telefone = w.phone_number
                              OR c.telefone = telefone_variante(w.phone_number)
                              OR EXISTS (SELECT 1 FROM oraculo_contato_telefone t
                                          WHERE t.tenant_id = w.tenant_id
                                            AND t.contato_id = c.id
                                            AND t.excluido_em IS NULL
                                            AND telefone_chave(t.telefone)
                                                = telefone_chave(w.phone_number)))
                       ORDER BY COALESCE(c.id = w.contact_id, FALSE) DESC, c.id
                       LIMIT 1) f ON TRUE
                WHERE w.tenant_id = $1 AND w.excluido_em IS NULL
                ORDER BY w.active DESC, w.name"#,
        )
        .bind(ctx.tenant_id)
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows)
    }

    #[tracing::instrument(skip_all, fields(id = id))]
    async fn atualizar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
        name: &str,
        phone_number: &str,
        active: bool,
    ) -> Result<Option<WhiteList>, DbError> {
        ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;
        DbError::exigir_telefone_canonico(phone_number)?;
        let row = sqlx::query_as::<_, WhiteList>(
            r#"UPDATE whatsapp_whitelist
                  SET name = $3, phone_number = $4, active = $5
                WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
            RETURNING id, tenant_id, contact_id, name, phone_number, active, created_at"#,
        )
        .bind(ctx.tenant_id)
        .bind(id)
        .bind(name)
        .bind(phone_number)
        .bind(active)
        .fetch_optional(&mut **tx)
        .await
        .map_err(DbError::from_sqlx_unique)?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(id = id))]
    async fn remover(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<bool, DbError> {
        ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;
        // Excluir não apaga (doc 39): o número volta a ser atendido, e a linha
        // fica só para a auditoria. `active = false` tira-o da checagem de
        // ignorados, que só olha os ativos.
        let r = sqlx::query(
            r#"UPDATE whatsapp_whitelist
                  SET active = false, excluido_em = NOW(), excluido_por_id = NULLIF($3, 0)
                WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL"#,
        )
        .bind(ctx.tenant_id)
        .bind(id)
        .bind(ctx.user_id)
        .execute(&mut **tx)
        .await?;
        Ok(r.rows_affected() > 0)
    }
}

/// D21 (plano 47) — a condição "este número é ignorado", para consultas que têm
/// a linha do contato em `c`: há uma entrada valendo (ativa e não excluída) com
/// o número em qualquer das formas. É a mesma regra da ingestão.
#[macro_export]
macro_rules! numero_na_lista_branca {
    ($numero:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM whatsapp_whitelist wn
                      WHERE wn.tenant_id = c.tenant_id
                        AND wn.active AND wn.excluido_em IS NULL
                        AND wn.phone_number IN (",
            $numero,
            ", telefone_variante(",
            $numero,
            ")))"
        )
    };
}

/// A1 (plano 44) — a condição "alguma entrada valendo da lista branca alcança o
/// contato `c`": ligada a ele, ou com um dos números dele.
#[macro_export]
macro_rules! contato_com_numero_ignorado {
    () => {
        "EXISTS (SELECT 1 FROM whatsapp_whitelist w
                  WHERE w.tenant_id = c.tenant_id
                    AND w.active AND w.excluido_em IS NULL
                    AND (w.contact_id = c.id
                         OR w.phone_number IN (c.telefone, telefone_variante(c.telefone))
                         OR EXISTS (SELECT 1 FROM oraculo_contato_telefone wt
                                     WHERE wt.tenant_id = c.tenant_id AND wt.contato_id = c.id
                                       AND wt.excluido_em IS NULL
                                       AND w.phone_number
                                           IN (wt.telefone, telefone_variante(wt.telefone)))))"
    };
}

/// D21 — a condição "o contato `c` está na lista branca": **todos** os números
/// dele são ignorados. Um número ignorado não cala a pessoa inteira. Contato sem
/// número na tabela vale pela entrada ligada a ele ou pela coluna.
#[macro_export]
macro_rules! contato_na_lista_branca {
    () => {
        concat!(
            "(",
            $crate::contato_com_numero_ignorado!(),
            " AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone nt
                               WHERE nt.tenant_id = c.tenant_id AND nt.contato_id = c.id
                                 AND nt.excluido_em IS NULL
                                 AND NOT ",
            $crate::numero_na_lista_branca!("nt.telefone"),
            "))"
        )
    };
}

/// A1 — o estado da lista branca de um contato depois do pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct EstadoListaBranca {
    /// O contato está (ou ficou) na lista branca.
    pub na_lista: bool,
    /// Atendimentos abertos do contato: continuam no quadro (A-D8), e o
    /// diálogo da tela avisa quantos são.
    pub atendimentos_abertos: i64,
    /// `true` só quando o banco mudou (não na simulação nem quando o contato
    /// já estava no estado pedido).
    pub alterado: bool,
}

/// A1 (plano 44) — põe **todos os números** do contato na lista branca ou os
/// tira dela. Para um número só, a porta é a tela "Não atender" (D21).
///
/// - `na_lista = true`: para cada número, reativa a entrada que já existe (em
///   qualquer forma) ou cria uma, com o nome do contato e o `contact_id`;
/// - `na_lista = false`: desativa (`active = false`) todas as entradas do
///   contato, sem apagar — a memória de que o número esteve fora fica (A-D7);
/// - `simulacao`: não altera nada; devolve o estado atual e os atendimentos
///   abertos, que é o texto do diálogo de confirmação.
///
/// Idempotente: pedir o estado em que o contato já está devolve
/// `alterado = false`. `None` quando o contato não existe, está excluído ou é
/// de outro tenant — os três respondem igual. Exige `operacional:admin` ou
/// `tenant:admin` (A-D5): ignorar um número cala o atendimento dele para
/// todos. Nada de telefone ou nome no span.
#[tracing::instrument(skip_all, fields(contato_id = contato_id, na_lista = na_lista, simulacao = simulacao))]
pub async fn definir_para_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    na_lista: bool,
    simulacao: bool,
) -> Result<Option<EstadoListaBranca>, DbError> {
    ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;

    let contato = sqlx::query_as::<_, (String, Vec<String>, bool, bool, i64)>(concat!(
        "SELECT COALESCE(NULLIF(TRIM(c.nome_contato), ''),
                         NULLIF(TRIM(c.nome_perfil_whatsapp), ''), ''),
                COALESCE((SELECT array_agg(t.telefone::text ORDER BY t.principal DESC, t.id)
                            FROM oraculo_contato_telefone t
                           WHERE t.tenant_id = c.tenant_id AND t.contato_id = c.id
                             AND t.excluido_em IS NULL),
                         array_remove(ARRAY[c.telefone::text], NULL)),
                ",
        contato_na_lista_branca!(),
        ", ",
        contato_com_numero_ignorado!(),
        ",
                (SELECT COUNT(*) FROM oraculo_atendimento a
                  WHERE a.tenant_id = c.tenant_id AND a.contato_id = c.id
                    AND a.excluido_em IS NULL
                    AND a.status NOT IN ('resolvido', 'cancelado', 'arquivado'))
           FROM oraculo_contato c
          WHERE c.tenant_id = $1 AND c.id = $2 AND c.excluido_em IS NULL"
    ))
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((nome, telefones, todos, algum, atendimentos_abertos)) = contato else {
        return Ok(None);
    };

    // Tirar da lista vale enquanto algum número estiver nela; pôr, enquanto
    // algum estiver fora.
    let ja_esta = if na_lista { todos } else { !algum };
    if simulacao || ja_esta {
        return Ok(Some(EstadoListaBranca {
            na_lista: todos,
            atendimentos_abertos,
            alterado: false,
        }));
    }

    // Trava do telefone: a entrada da lista guarda a forma canônica do número —
    // foi copiar o `5588…:66` de um contato legado que pôs o sufixo de aparelho
    // na tela "Não atender". O que não for telefone não vira entrada.
    let telefones: Vec<String> = telefones
        .iter()
        .filter_map(|t| {
            domain_whatsapp::telefone::canonico(t, domain_whatsapp::telefone::Origem::Provedor).ok()
        })
        .collect();

    if na_lista {
        if telefones.is_empty() {
            // Sem telefone não há o que a ingestão comparar.
            return Ok(None);
        }
        for telefone in &telefones {
            ignorar_numero(tx, ctx, contato_id, telefone, &nome).await?;
        }
    } else {
        let formas: Vec<String> = telefones
            .iter()
            .flat_map(|t| domain_whatsapp::telefone::variantes(t))
            .collect();
        sqlx::query(
            r#"UPDATE whatsapp_whitelist
                  SET active = false
                WHERE tenant_id = $1 AND excluido_em IS NULL AND active
                  AND (contact_id = $2 OR phone_number = ANY($3::text[]))"#,
        )
        .bind(ctx.tenant_id)
        .bind(contato_id)
        .bind(&formas)
        .execute(&mut **tx)
        .await?;
    }

    Ok(Some(EstadoListaBranca {
        na_lista,
        atendimentos_abertos,
        alterado: true,
    }))
}

/// Põe um número do contato na lista branca: reativa a entrada viva dele, em
/// qualquer das formas, ou cria uma. O índice único (tenant, telefone) das vivas
/// impede duas.
async fn ignorar_numero(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    telefone: &str,
    nome: &str,
) -> Result<(), DbError> {
    let reativadas = sqlx::query(
        r#"UPDATE whatsapp_whitelist
              SET active = true, contact_id = COALESCE(contact_id, $2)
            WHERE tenant_id = $1 AND excluido_em IS NULL
              AND phone_number = ANY($3::text[])"#,
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(domain_whatsapp::telefone::variantes(telefone))
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if reativadas > 0 {
        return Ok(());
    }
    let rotulo: String = if nome.is_empty() { telefone } else { nome }
        .chars()
        .take(100)
        .collect();
    DbError::exigir_telefone_canonico(telefone)?;
    sqlx::query(
        r#"INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number, contact_id)
           VALUES ($1, $2, $3, $4)"#,
    )
    .bind(ctx.tenant_id)
    .bind(rotulo)
    .bind(telefone)
    .bind(contato_id)
    .execute(&mut **tx)
    .await
    .map_err(DbError::from_sqlx_unique)?;
    Ok(())
}

/// A-D9 — vincula ao contato recém-criado a entrada da lista sem contato
/// que tem o mesmo telefone (em qualquer forma). Chamado por quem cria o
/// contato de propósito (`criar_manual`).
pub async fn vincular_entrada_orfa(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    telefone: &str,
) -> Result<(), DbError> {
    sqlx::query(
        r#"UPDATE whatsapp_whitelist
              SET contact_id = $2
            WHERE tenant_id = $1 AND contact_id IS NULL AND excluido_em IS NULL
              AND (phone_number = $3 OR phone_number = telefone_variante($3))"#,
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(telefone)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
