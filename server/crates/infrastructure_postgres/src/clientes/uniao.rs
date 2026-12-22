//! Juntar dois contatos da mesma pessoa, desfazer e sugerir duplicados
//! (plano 47, F5).
//!
//! O que era do contato **unido** passa ao **principal**: números, e-mails,
//! empresas, conversas, vínculos do WhatsApp e nomes anteriores. O unido fica
//! excluído, com `metadados.unido_a`. Cada linha que mudou vira um item da
//! junção, e é por eles que se desfaz.
//!
//! Tudo acontece na transação de quem chama, com os números dos dois contatos
//! travados na mesma ordem da ingestão: uma mensagem que chega durante a junção
//! espera e já encontra o dono certo. Nenhuma função loga nome, telefone,
//! e-mail ou observação.

use chrono::{DateTime, Utc};
use domain_contatos::uniao::{self as regra, Escolhas, Ficha, DIAS_PARA_DESFAZER};
use sqlx::{types::Json, Postgres, Transaction};

use super::contato_numeros::travar_dos_contatos;
use crate::{errors::DbError, security::RequestContext};

const ESCOPOS: [&str; 2] = ["operacional:admin", "tenant:admin"];

/// Quantas duplas a lista de sugestões mostra por vez.
pub const LIMITE_SUGESTOES: i64 = 50;

/// Um contato nas telas de junção, a partir da linha `c`.
macro_rules! contato_em_json {
    () => {
        concat!(
            "jsonb_build_object(
                'id', c.id,
                'nome', COALESCE(NULLIF(btrim(c.nome_contato), ''),
                                 NULLIF(btrim(c.nome_perfil_whatsapp), ''), ''),
                'telefone', COALESCE(c.telefone, ''),
                'empresa', ",
            crate::empresa_do_contato!(),
            ",
                'criado_em', EXTRACT(EPOCH FROM c.data_cadastro)::bigint,
                'numeros', (SELECT COUNT(*) FROM oraculo_contato_telefone jn
                             WHERE jn.tenant_id = c.tenant_id AND jn.contato_id = c.id
                               AND jn.excluido_em IS NULL),
                'emails', (SELECT COUNT(*) FROM oraculo_contato_email je
                            WHERE je.tenant_id = c.tenant_id AND je.contato_id = c.id),
                'empresas', (SELECT COUNT(*) FROM oraculo_cliente_contatos jv
                              WHERE jv.tenant_id = c.tenant_id AND jv.contato_id = c.id),
                'conversas', (SELECT COUNT(*) FROM oraculo_atendimento ja
                               WHERE ja.tenant_id = c.tenant_id AND ja.contato_id = c.id
                                 AND ja.excluido_em IS NULL),
                'conversas_abertas', (SELECT COUNT(*) FROM oraculo_atendimento ja
                               WHERE ja.tenant_id = c.tenant_id AND ja.contato_id = c.id
                                 AND ja.excluido_em IS NULL
                                 AND ja.status NOT IN ('resolvido', 'cancelado', 'arquivado')),
                'ia_ativa', c.ia_ativa,
                'com_numero_ignorado', ",
            crate::contato_com_numero_ignorado!(),
            ")"
        )
    };
}

/// O que a junção vai fazer, antes de fazer.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Previa {
    pub principal: serde_json::Value,
    pub unido: serde_json::Value,
    pub conflitos: Vec<regra::Conflito>,
    /// A IA do contato que resulta.
    pub ia_ativa: bool,
    /// Resumo do estado dos dois contatos: a confirmação o devolve, e a junção
    /// é recusada se algo mudou nesse meio-tempo.
    pub resumo: String,
}

/// Como terminou um pedido de junção.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoUniao {
    Feita(ResultadoUniao),
    /// Um dos dois não existe, foi excluído ou é de outro tenant.
    NaoEncontrado,
    /// Algo mudou nos contatos depois da prévia.
    Mudou,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultadoUniao {
    pub uniao_id: i32,
    pub conversas: i64,
    pub numeros: i64,
    pub emails: i64,
    pub empresas: i64,
}

/// Como terminou um pedido de desfazer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoReversao {
    Desfeita {
        principal_id: i32,
        unido_id: i32,
        /// Campos editados depois da junção: ficaram como estão no principal.
        campos_mantidos: Vec<&'static str>,
        conversas: i64,
    },
    NaoEncontrada,
    JaDesfeita,
    ForaDoPrazo,
    /// Há junção mais nova com um dos dois: ela tem de ser desfeita antes.
    HaMaisNova,
    /// Um número que veio do unido já não está no principal.
    NumeroSaiu,
}

/// Uma junção na lista.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct UniaoResumo {
    pub id: i32,
    pub principal_id: i32,
    pub principal_nome: String,
    pub unido_nome: String,
    pub conversas: i32,
    pub criado_em: i64,
    /// Até quando pode ser desfeita.
    pub expira_em: i64,
    pub feita_por: String,
    pub desfeita: bool,
    pub pode_desfazer: bool,
}

/// Dois contatos que podem ser a mesma pessoa.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct Sugestao {
    pub a: serde_json::Value,
    pub b: serde_json::Value,
    /// Motivos, por código (`mesmo_nome`, `mesmo_email`...).
    pub motivos: Vec<String>,
    pub forte: bool,
}

/// O principal antes e depois da junção. Tem dado pessoal: some em 30 dias.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct FotoDoPrincipal {
    ficha: Ficha,
    telefone: Option<String>,
    email: Option<String>,
    ultima_interacao: DateTime<Utc>,
    /// O que a IA leu das conversas (`metadados.entidades`).
    #[serde(default)]
    entidades: Option<serde_json::Value>,
}

async fn foto(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Option<FotoDoPrincipal>, DbError> {
    type Linha = (
        Json<Ficha>,
        Option<String>,
        Option<String>,
        DateTime<Utc>,
        Option<serde_json::Value>,
    );
    let linha: Option<Linha> = sqlx::query_as(
        "SELECT jsonb_build_object(
                    'nome', nome_contato, 'nome_perfil', nome_perfil_whatsapp,
                    'cargo', cargo, 'setor', setor, 'segmento', segmento,
                    'observacoes', observacoes, 'ia_ativa', ia_ativa, 'ativo', ativo,
                    'foto', foto_perfil, 'foto_origem', foto_perfil_url_origem,
                    'campos_pela_ia', campos_pela_ia),
                telefone, email, ultima_interacao, metadados->'entidades'
           FROM oraculo_contato
          WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(linha.map(
        |(Json(ficha), telefone, email, ultima_interacao, entidades)| FotoDoPrincipal {
            ficha,
            telefone,
            email,
            ultima_interacao,
            entidades,
        },
    ))
}

async fn gravar_ficha(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    f: &Ficha,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE oraculo_contato
            SET nome_contato = $3, nome_perfil_whatsapp = $4, cargo = $5, setor = $6,
                segmento = $7, observacoes = $8, ia_ativa = $9, ativo = $10,
                foto_perfil = $11, foto_perfil_url_origem = $12, campos_pela_ia = $13
          WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(&f.nome)
    .bind(&f.nome_perfil)
    .bind(&f.cargo)
    .bind(&f.setor)
    .bind(&f.segmento)
    .bind(&f.observacoes)
    .bind(f.ia_ativa)
    .bind(f.ativo)
    .bind(&f.foto)
    .bind(&f.foto_origem)
    .bind(&f.campos_pela_ia)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn gravar_entidades(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    entidades: Option<&serde_json::Value>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE oraculo_contato
            SET metadados = CASE WHEN $3::jsonb IS NULL THEN metadados - 'entidades'
                                 ELSE jsonb_set(COALESCE(metadados, '{}'::jsonb),
                                                '{entidades}', $3::jsonb) END
          WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(entidades)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// O que a IA leu dos dois; onde os dois têm, vale o do principal.
fn unir_entidades(
    principal: Option<&serde_json::Value>,
    unido: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    let (Some(p), Some(u)) = (
        principal.and_then(|v| v.as_object()),
        unido.and_then(|v| v.as_object()),
    ) else {
        return principal.or(unido).cloned();
    };
    let mut r = u.clone();
    r.extend(p.clone());
    Some(serde_json::Value::Object(r))
}

/// A junção vigente mais nova em que o contato é o que ficou.
pub(crate) async fn ultima_recebida(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Option<i32>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT MAX(id) FROM contato_uniao
          WHERE tenant_id = $1 AND principal_id = $2 AND desfeita_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_one(&mut **tx)
    .await?)
}

/// O resumo do estado dos dois contatos. A última interação fica de fora: uma
/// mensagem que chega entre a prévia e a confirmação não muda a decisão.
async fn resumo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    principal: i32,
    unido: i32,
) -> Result<String, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT encode(sha256(convert_to(jsonb_build_array(
             $2::int, $3::int,
             (SELECT jsonb_agg(jsonb_build_array(c.id, c.nome_contato, c.telefone, c.email,
                         c.cargo, c.setor, c.segmento, c.observacoes, c.ia_ativa, c.ativo)
                       ORDER BY c.id)
                FROM oraculo_contato c
               WHERE c.tenant_id = $1 AND c.id IN ($2, $3) AND c.excluido_em IS NULL),
             (SELECT jsonb_agg(jsonb_build_array(t.id, t.contato_id, t.telefone, t.principal)
                       ORDER BY t.id)
                FROM oraculo_contato_telefone t
               WHERE t.tenant_id = $1 AND t.contato_id IN ($2, $3) AND t.excluido_em IS NULL),
             (SELECT jsonb_agg(jsonb_build_array(e.id, e.contato_id, e.email, e.principal)
                       ORDER BY e.id)
                FROM oraculo_contato_email e
               WHERE e.tenant_id = $1 AND e.contato_id IN ($2, $3)),
             (SELECT jsonb_agg(jsonb_build_array(v.id, v.contato_id, v.cliente_id, v.principal)
                       ORDER BY v.id)
                FROM oraculo_cliente_contatos v
               WHERE v.tenant_id = $1 AND v.contato_id IN ($2, $3)),
             (SELECT jsonb_agg(a.id ORDER BY a.id)
                FROM oraculo_atendimento a
               WHERE a.tenant_id = $1 AND a.contato_id = $3 AND a.excluido_em IS NULL)
         )::text, 'UTF8')), 'hex')",
    )
    .bind(ctx.tenant_id)
    .bind(principal)
    .bind(unido)
    .fetch_one(&mut **tx)
    .await?)
}

/// O que aconteceria ao juntar `unido` em `principal`. `None` = um dos dois não
/// existe neste tenant, ou é o mesmo contato.
#[tracing::instrument(skip_all, fields(principal_id = principal, unido_id = unido))]
pub async fn prever(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    principal: i32,
    unido: i32,
) -> Result<Option<Previa>, DbError> {
    ctx.exigir_qualquer(&ESCOPOS)?;
    if principal == unido {
        return Ok(None);
    }
    // O resumo primeiro: se algo mudar no meio desta leitura, a junção recusa.
    let resumo = resumo(tx, ctx, principal, unido).await?;
    let (Some(fp), Some(fu)) = (foto(tx, ctx, principal).await?, foto(tx, ctx, unido).await?)
    else {
        return Ok(None);
    };
    let mut lados = Vec::with_capacity(2);
    for id in [principal, unido] {
        let v: Option<serde_json::Value> = sqlx::query_scalar(concat!(
            "SELECT ",
            contato_em_json!(),
            " FROM oraculo_contato c
              WHERE c.tenant_id = $1 AND c.id = $2 AND c.excluido_em IS NULL"
        ))
        .bind(ctx.tenant_id)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
        let Some(v) = v else { return Ok(None) };
        lados.push(v);
    }
    let resultado = regra::unir(&fp.ficha, &fu.ficha, &Escolhas::new(), "");
    let (Some(unido), Some(principal)) = (lados.pop(), lados.pop()) else {
        return Ok(None);
    };
    Ok(Some(Previa {
        principal,
        unido,
        conflitos: regra::conflitos(&fp.ficha, &fu.ficha),
        ia_ativa: resultado.ia_ativa,
        resumo,
    }))
}

/// Suspende (ou retoma) os gatilhos de espelho nesta transação (migração 0074).
async fn sem_espelho(tx: &mut Transaction<'_, Postgres>, ligado: bool) -> Result<(), DbError> {
    sqlx::query("SELECT set_config('app.sem_espelho', $1, true)")
        .bind(if ligado { "on" } else { "off" })
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Trava as linhas dos dois contatos, na ordem do id. `false` = falta um deles.
async fn travar_vivos(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    ids: [i32; 2],
) -> Result<bool, DbError> {
    let achados: Vec<i32> = sqlx::query_scalar(
        "SELECT id FROM oraculo_contato
          WHERE tenant_id = $1 AND id = ANY($2::int[]) AND excluido_em IS NULL
          ORDER BY id FOR UPDATE",
    )
    .bind(ctx.tenant_id)
    .bind(&ids[..])
    .fetch_all(&mut **tx)
    .await?;
    Ok(achados.len() == 2)
}

/// As movimentações: `$1` = tenant, `$2` = principal, `$3` = unido, `$4` = a
/// junção. Cada uma registra o item e troca o dono na mesma instrução.
macro_rules! mover {
    ($tabela:literal, $dono:literal, $antes:literal, $extra:literal, $filtro:literal) => {
        concat!(
            "WITH m AS (SELECT x.id, ",
            $antes,
            " AS antes FROM ",
            $tabela,
            " x WHERE x.tenant_id = $1 AND x.",
            $dono,
            " = $3",
            $filtro,
            "), i AS (INSERT INTO contato_uniao_item
                        (tenant_id, uniao_id, tabela, linha_id, acao, antes)
                 SELECT $1, $4, '",
            $tabela,
            "', m.id, 'movido', m.antes FROM m)
             UPDATE ",
            $tabela,
            " x SET ",
            $dono,
            " = $2",
            $extra,
            " FROM m WHERE x.tenant_id = $1 AND x.id = m.id"
        )
    };
}

const MOVER_NUMEROS: &str = mover!(
    "oraculo_contato_telefone",
    "contato_id",
    "jsonb_build_object('principal', x.principal, 'chave', telefone_chave(x.telefone))",
    ", principal = FALSE",
    " AND x.excluido_em IS NULL"
);
const MOVER_EMAILS: &str = mover!(
    "oraculo_contato_email",
    "contato_id",
    "jsonb_build_object('principal', x.principal)",
    ", principal = FALSE",
    " AND NOT EXISTS (SELECT 1 FROM oraculo_contato_email y
                       WHERE y.tenant_id = $1 AND y.contato_id = $2
                         AND lower(y.email) = lower(x.email))"
);
const MOVER_EMPRESAS: &str = mover!(
    "oraculo_cliente_contatos",
    "contato_id",
    "jsonb_build_object('principal', x.principal)",
    ", principal = FALSE",
    " AND NOT EXISTS (SELECT 1 FROM oraculo_cliente_contatos y
                       WHERE y.tenant_id = $1 AND y.contato_id = $2
                         AND y.cliente_id = x.cliente_id)"
);
const MOVER_CONVERSAS: &str = mover!("oraculo_atendimento", "contato_id", "NULL::jsonb", "", "");
const MOVER_WHATSAPP: &str = mover!("whatsapp_contact", "contact_id", "NULL::jsonb", "", "");
const MOVER_LISTA_BRANCA: &str = mover!("whatsapp_whitelist", "contact_id", "NULL::jsonb", "", "");
const MOVER_NOMES: &str = mover!(
    "contato_nome_historico",
    "contato_id",
    "NULL::jsonb",
    "",
    ""
);

/// Junta `unido` em `principal`. `resumo_visto` é o da prévia que a pessoa
/// confirmou.
#[tracing::instrument(
    skip_all,
    name = "contato.unir",
    fields(
        principal_id = principal,
        unido_id = unido,
        uniao_id = tracing::field::Empty,
        conversas = tracing::field::Empty,
        numeros = tracing::field::Empty,
    )
)]
pub async fn juntar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    principal: i32,
    unido: i32,
    escolhas: &Escolhas,
    resumo_visto: &str,
) -> Result<DesfechoUniao, DbError> {
    ctx.exigir_qualquer(&ESCOPOS)?;
    if principal == unido {
        return Ok(DesfechoUniao::NaoEncontrado);
    }
    // Números antes das linhas: a ordem da ingestão. Um número que entrasse
    // entre a prévia e esta trava muda o resumo, e a junção é recusada.
    travar_dos_contatos(tx, ctx, &[principal, unido], &[]).await?;
    if !travar_vivos(tx, ctx, [principal, unido]).await? {
        return Ok(DesfechoUniao::NaoEncontrado);
    }
    if resumo(tx, ctx, principal, unido).await? != resumo_visto {
        return Ok(DesfechoUniao::Mudou);
    }
    let (Some(antes), Some(outro)) = (foto(tx, ctx, principal).await?, foto(tx, ctx, unido).await?)
    else {
        return Ok(DesfechoUniao::NaoEncontrado);
    };
    let data: String =
        sqlx::query_scalar("SELECT to_char(NOW() AT TIME ZONE 'America/Sao_Paulo', 'DD/MM/YYYY')")
            .fetch_one(&mut **tx)
            .await?;
    let uniao_id: i32 = sqlx::query_scalar(
        "INSERT INTO contato_uniao (tenant_id, principal_id, unido_id, escolhas, criado_por_id)
         VALUES ($1, $2, $3, $4, NULLIF($5, 0)) RETURNING id",
    )
    .bind(ctx.tenant_id)
    .bind(principal)
    .bind(unido)
    .bind(Json(escolhas))
    .bind(ctx.user_id)
    .fetch_one(&mut **tx)
    .await?;

    // Cada conversa fica com o número em que aconteceu, antes de o principal
    // de qualquer um dos dois mudar.
    sqlx::query(
        "UPDATE oraculo_atendimento a SET telefone_conversa = c.telefone
           FROM oraculo_contato c
          WHERE a.tenant_id = $1 AND a.contato_id = ANY($2::int[])
            AND a.telefone_conversa IS NULL
            AND c.tenant_id = a.tenant_id AND c.id = a.contato_id
            AND c.telefone ~ '^[0-9]{8,15}$'",
    )
    .bind(ctx.tenant_id)
    .bind(&[principal, unido][..])
    .execute(&mut **tx)
    .await?;

    sem_espelho(tx, true).await?;
    // O unido sai primeiro: o telefone é único entre os contatos vivos. Os
    // números dele não são liberados, porque passam ao principal.
    sqlx::query(
        "UPDATE oraculo_contato
            SET excluido_em = NOW(), excluido_por_id = NULLIF($4, 0),
                metadados = metadados || jsonb_build_object('unido_a', $3::int)
          WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(unido)
    .bind(principal)
    .bind(ctx.user_id)
    .execute(&mut **tx)
    .await?;

    let conversas: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oraculo_atendimento
          WHERE tenant_id = $1 AND contato_id = $2 AND excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(unido)
    .fetch_one(&mut **tx)
    .await?;
    let mut movidos = [0i64; 7];
    for (n, sql) in movidos.iter_mut().zip([
        MOVER_NUMEROS,
        MOVER_EMAILS,
        MOVER_EMPRESAS,
        MOVER_CONVERSAS,
        MOVER_WHATSAPP,
        MOVER_LISTA_BRANCA,
        MOVER_NOMES,
    ]) {
        *n = sqlx::query(sql)
            .bind(ctx.tenant_id)
            .bind(principal)
            .bind(unido)
            .bind(uniao_id)
            .execute(&mut **tx)
            .await?
            .rows_affected() as i64;
    }

    let depois = regra::unir(&antes.ficha, &outro.ficha, escolhas, &data);
    gravar_ficha(tx, ctx, principal, &depois).await?;
    if outro.entidades.is_some() {
        let entidades = unir_entidades(antes.entidades.as_ref(), outro.entidades.as_ref());
        gravar_entidades(tx, ctx, principal, entidades.as_ref()).await?;
    }
    promover_telefone_do_unido(tx, ctx, principal, uniao_id, antes.telefone.as_deref()).await?;
    acertar_principais(
        tx,
        ctx,
        principal,
        antes.telefone.as_deref(),
        antes.email.as_deref(),
    )
    .await?;
    super::clientes::garantir_empresa_principal(tx, ctx, principal).await?;
    let ultima_interacao = antes.ultima_interacao.max(outro.ultima_interacao);
    sqlx::query(
        "UPDATE oraculo_contato SET ultima_interacao = $3 WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(principal)
    .bind(ultima_interacao)
    .execute(&mut **tx)
    .await?;
    sem_espelho(tx, false).await?;

    let depois = foto(tx, ctx, principal).await?.ok_or(DbError::NotFound)?;
    sqlx::query(
        "INSERT INTO contato_uniao_item (tenant_id, uniao_id, tabela, linha_id, acao, antes, depois)
         VALUES ($1, $2, 'oraculo_contato', $3, 'ficha', $4, $5)",
    )
    .bind(ctx.tenant_id)
    .bind(uniao_id)
    .bind(principal)
    .bind(Json(&antes))
    .bind(Json(&depois))
    .execute(&mut **tx)
    .await?;
    sqlx::query("UPDATE contato_uniao SET conversas = $3 WHERE tenant_id = $1 AND id = $2")
        .bind(ctx.tenant_id)
        .bind(uniao_id)
        .bind(conversas as i32)
        .execute(&mut **tx)
        .await?;

    let span = tracing::Span::current();
    span.record("uniao_id", uniao_id);
    span.record("conversas", conversas);
    span.record("numeros", movidos[0]);
    Ok(DesfechoUniao::Feita(ResultadoUniao {
        uniao_id,
        conversas,
        numeros: movidos[0],
        emails: movidos[1],
        empresas: movidos[2],
    }))
}

/// Quando o principal só tem o identificador do WhatsApp (ou nenhum número), o
/// telefone que veio do unido passa a ser o principal.
async fn promover_telefone_do_unido(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    uniao_id: i32,
    telefone_da_coluna: Option<&str>,
) -> Result<(), DbError> {
    let promovido: Option<i32> = sqlx::query_scalar(
        "SELECT t.id
           FROM oraculo_contato_telefone t
           JOIN contato_uniao_item i
             ON i.tenant_id = t.tenant_id AND i.uniao_id = $3 AND i.linha_id = t.id
            AND i.tabela = 'oraculo_contato_telefone'
          WHERE t.tenant_id = $1 AND t.contato_id = $2 AND t.excluido_em IS NULL
            AND t.tipo = 'telefone'
            AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone p
                             WHERE p.tenant_id = $1 AND p.contato_id = $2
                               AND p.excluido_em IS NULL AND p.principal
                               AND p.tipo = 'telefone')
          ORDER BY (telefone_chave(t.telefone) = telefone_chave($4)) IS TRUE DESC,
                   (i.antes->>'principal')::boolean DESC, t.id
          LIMIT 1",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(uniao_id)
    .bind(telefone_da_coluna)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(id) = promovido else { return Ok(()) };
    // O índice único parcial não é adiável: o anterior sai antes.
    for sql in [
        "UPDATE oraculo_contato_telefone SET principal = FALSE
          WHERE tenant_id = $1 AND contato_id = $2 AND id <> $3
            AND principal AND excluido_em IS NULL",
        "UPDATE oraculo_contato_telefone SET principal = TRUE
          WHERE tenant_id = $1 AND contato_id = $2 AND id = $3",
    ] {
        sqlx::query(sql)
            .bind(ctx.tenant_id)
            .bind(contato_id)
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Garante um número e um e-mail principais (de preferência os que já eram) e
/// copia os dois para as colunas do contato. Faz à mão o que os gatilhos
/// suspensos fariam.
async fn acertar_principais(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    telefone: Option<&str>,
    email: Option<&str>,
) -> Result<(), DbError> {
    for (sql, preferido) in [
        (
            "UPDATE oraculo_contato_telefone SET principal = TRUE
              WHERE tenant_id = $1
                AND id = (SELECT t.id FROM oraculo_contato_telefone t
                           WHERE t.tenant_id = $1 AND t.contato_id = $2 AND t.excluido_em IS NULL
                           ORDER BY (telefone_chave(t.telefone) = telefone_chave($3)) IS TRUE DESC,
                                    (t.tipo = 'telefone') DESC, t.id
                           LIMIT 1)
                AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone p
                                 WHERE p.tenant_id = $1 AND p.contato_id = $2
                                   AND p.excluido_em IS NULL AND p.principal)",
            telefone,
        ),
        (
            "UPDATE oraculo_contato_email SET principal = TRUE
              WHERE tenant_id = $1
                AND id = (SELECT e.id FROM oraculo_contato_email e
                           WHERE e.tenant_id = $1 AND e.contato_id = $2
                           ORDER BY (lower(e.email) = lower($3)) IS TRUE DESC, e.id
                           LIMIT 1)
                AND NOT EXISTS (SELECT 1 FROM oraculo_contato_email p
                                 WHERE p.tenant_id = $1 AND p.contato_id = $2 AND p.principal)",
            email,
        ),
    ] {
        sqlx::query(sql)
            .bind(ctx.tenant_id)
            .bind(contato_id)
            .bind(preferido)
            .execute(&mut **tx)
            .await?;
    }
    // Contato antigo sem número na tabela (o número é de outro, mais velho)
    // continua com o da coluna, se ninguém mais o tem entre os vivos.
    sqlx::query(
        "UPDATE oraculo_contato c
            SET telefone = COALESCE(
                    (SELECT t.telefone FROM oraculo_contato_telefone t
                      WHERE t.tenant_id = $1 AND t.contato_id = $2
                        AND t.principal AND t.excluido_em IS NULL),
                    (SELECT $3::text
                      WHERE NOT EXISTS (SELECT 1 FROM oraculo_contato o
                                         WHERE o.tenant_id = $1 AND o.id <> $2
                                           AND o.excluido_em IS NULL AND o.telefone = $3))),
                email = (SELECT e.email FROM oraculo_contato_email e
                          WHERE e.tenant_id = $1 AND e.contato_id = $2 AND e.principal),
                campos_pela_ia = CASE
                    WHEN ('email' = ANY(c.campos_pela_ia)) = COALESCE(
                            (SELECT e.pela_ia FROM oraculo_contato_email e
                              WHERE e.tenant_id = $1 AND e.contato_id = $2 AND e.principal), FALSE)
                    THEN c.campos_pela_ia
                    WHEN 'email' = ANY(c.campos_pela_ia)
                    THEN array_remove(c.campos_pela_ia, 'email')
                    ELSE array_append(c.campos_pela_ia, 'email') END
          WHERE c.tenant_id = $1 AND c.id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(telefone)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// As devoluções: `$1` = tenant, `$2` = principal, `$3` = unido, `$4` = a
/// junção. Só volta o que continua no principal.
macro_rules! devolver {
    ($tabela:literal, $dono:literal, $extra:literal, $filtro:literal) => {
        concat!(
            "UPDATE ",
            $tabela,
            " x SET ",
            $dono,
            " = $3",
            $extra,
            " FROM contato_uniao_item i
              WHERE i.tenant_id = $1 AND i.uniao_id = $4 AND i.tabela = '",
            $tabela,
            "' AND i.acao = 'movido' AND x.id = i.linha_id
                AND x.tenant_id = $1 AND x.",
            $dono,
            " = $2",
            $filtro
        )
    };
}

const DEVOLVER: [&str; 7] = [
    devolver!(
        "oraculo_contato_telefone",
        "contato_id",
        ", principal = (i.antes->>'principal')::boolean",
        " AND x.excluido_em IS NULL"
    ),
    // O unido pode ter ficado com o mesmo endereço (não foi movido por já
    // existir no principal, que depois o apagou).
    devolver!(
        "oraculo_contato_email",
        "contato_id",
        ", principal = (i.antes->>'principal')::boolean",
        " AND NOT EXISTS (SELECT 1 FROM oraculo_contato_email y
                           WHERE y.tenant_id = $1 AND y.contato_id = $3
                             AND lower(y.email) = lower(x.email))"
    ),
    devolver!(
        "oraculo_cliente_contatos",
        "contato_id",
        ", principal = (i.antes->>'principal')::boolean",
        ""
    ),
    devolver!("whatsapp_contact", "contact_id", "", ""),
    devolver!("whatsapp_whitelist", "contact_id", "", ""),
    devolver!("contato_nome_historico", "contato_id", "", ""),
    devolver!("oraculo_atendimento", "contato_id", "", ""),
];

/// O que nasceu depois da junção em um número que volta ao unido: a conversa, a
/// conexão e a entrada da lista branca acompanham o número. `$4` = a junção.
///
/// A folga cobre a mensagem cuja transação começou antes da junção e esperou
/// por ela: a hora gravada é a do começo da transação.
const DEVOLVER_NOVOS: [&str; 3] = [
    "UPDATE oraculo_atendimento a SET contato_id = $3
       FROM contato_uniao u
      WHERE u.tenant_id = $1 AND u.id = $4 AND a.tenant_id = $1 AND a.contato_id = $2
        AND a.data_inicio >= u.criado_em - INTERVAL '5 minutes'
        AND telefone_chave(a.telefone_conversa) IN (
            SELECT telefone_chave(t.telefone) FROM oraculo_contato_telefone t
             WHERE t.tenant_id = $1 AND t.contato_id = $3 AND t.excluido_em IS NULL)",
    "UPDATE whatsapp_contact w SET contact_id = $3
      WHERE w.tenant_id = $1 AND w.contact_id = $2 AND $4::int IS NOT NULL
        AND telefone_chave(w.jid) IN (
            SELECT telefone_chave(t.telefone) FROM oraculo_contato_telefone t
             WHERE t.tenant_id = $1 AND t.contato_id = $3 AND t.excluido_em IS NULL)",
    "UPDATE whatsapp_whitelist w SET contact_id = $3
      WHERE w.tenant_id = $1 AND w.contact_id = $2 AND $4::int IS NOT NULL
        AND telefone_chave(w.phone_number) IN (
            SELECT telefone_chave(t.telefone) FROM oraculo_contato_telefone t
             WHERE t.tenant_id = $1 AND t.contato_id = $3 AND t.excluido_em IS NULL)",
];

/// Desfaz uma junção, até [`DIAS_PARA_DESFAZER`] dias depois. Campo editado
/// depois da junção não é sobrescrito. A dupla fica marcada como distinta.
#[tracing::instrument(
    skip_all,
    name = "contato.desfazer_uniao",
    fields(uniao_id = uniao_id, conversas = tracing::field::Empty)
)]
pub async fn desfazer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    uniao_id: i32,
) -> Result<DesfechoReversao, DbError> {
    ctx.exigir_qualquer(&ESCOPOS)?;
    let par: Option<(i32, i32)> = sqlx::query_as(
        "SELECT principal_id, unido_id FROM contato_uniao WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(uniao_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((principal, unido)) = par else {
        return Ok(DesfechoReversao::NaoEncontrada);
    };
    travar_dos_contatos(tx, ctx, &[principal, unido], &[]).await?;
    sqlx::query(
        "SELECT id FROM oraculo_contato
          WHERE tenant_id = $1 AND id = ANY($2::int[]) ORDER BY id FOR UPDATE",
    )
    .bind(ctx.tenant_id)
    .bind(&[principal, unido][..])
    .execute(&mut **tx)
    .await?;

    // Relido depois das travas: outra pessoa pode ter desfeito enquanto isto
    // esperava.
    let (desfeita, no_prazo, mais_nova, numero_saiu): (bool, bool, bool, bool) = sqlx::query_as(
        "SELECT u.desfeita_em IS NOT NULL,
                u.criado_em > NOW() - make_interval(days => $3),
                EXISTS (SELECT 1 FROM contato_uniao n
                         WHERE n.tenant_id = u.tenant_id AND n.id > u.id AND n.desfeita_em IS NULL
                           AND (n.principal_id IN (u.principal_id, u.unido_id)
                                OR n.unido_id IN (u.principal_id, u.unido_id))),
                EXISTS (SELECT 1 FROM contato_uniao_item i
                         WHERE i.tenant_id = u.tenant_id AND i.uniao_id = u.id
                           AND i.tabela = 'oraculo_contato_telefone'
                           AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone t
                                            WHERE t.tenant_id = u.tenant_id AND t.id = i.linha_id
                                              AND t.contato_id = u.principal_id
                                              AND t.excluido_em IS NULL
                                              AND telefone_chave(t.telefone)
                                                  = i.antes->>'chave'))
                OR EXISTS (SELECT 1 FROM oraculo_contato s
                             JOIN oraculo_contato o
                               ON o.tenant_id = s.tenant_id AND o.telefone = s.telefone
                              AND o.excluido_em IS NULL AND o.id NOT IN (u.principal_id, s.id)
                            WHERE s.tenant_id = u.tenant_id AND s.id = u.unido_id
                              AND NOT EXISTS (SELECT 1 FROM contato_uniao_item i
                                               WHERE i.tenant_id = u.tenant_id
                                                 AND i.uniao_id = u.id
                                                 AND i.tabela = 'oraculo_contato_telefone'))
           FROM contato_uniao u
          WHERE u.tenant_id = $1 AND u.id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(uniao_id)
    .bind(DIAS_PARA_DESFAZER)
    .fetch_one(&mut **tx)
    .await?;
    if desfeita {
        return Ok(DesfechoReversao::JaDesfeita);
    }
    let fotos: Option<(Json<FotoDoPrincipal>, Json<FotoDoPrincipal>)> = sqlx::query_as(
        "SELECT antes, depois FROM contato_uniao_item
          WHERE tenant_id = $1 AND uniao_id = $2 AND acao = 'ficha'
            AND antes IS NOT NULL AND depois IS NOT NULL",
    )
    .bind(ctx.tenant_id)
    .bind(uniao_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (Some((Json(antes), Json(depois))), true) = (fotos, no_prazo) else {
        return Ok(DesfechoReversao::ForaDoPrazo);
    };
    if mais_nova {
        return Ok(DesfechoReversao::HaMaisNova);
    }
    if numero_saiu {
        return Ok(DesfechoReversao::NumeroSaiu);
    }
    let Some(atual) = foto(tx, ctx, principal).await? else {
        return Ok(DesfechoReversao::ForaDoPrazo);
    };

    sem_espelho(tx, true).await?;
    let mut conversas = 0;
    // As sete devoluções, e por último a das conversas; depois o que nasceu nos
    // números que voltaram.
    for sql in DEVOLVER.iter().chain(&DEVOLVER_NOVOS) {
        let n = sqlx::query(*sql)
            .bind(ctx.tenant_id)
            .bind(principal)
            .bind(unido)
            .bind(uniao_id)
            .execute(&mut **tx)
            .await?
            .rows_affected() as i64;
        if sql.starts_with("UPDATE oraculo_atendimento") {
            conversas += n;
        }
    }
    let (ficha, campos_mantidos) = regra::reverter(&antes.ficha, &depois.ficha, &atual.ficha);
    gravar_ficha(tx, ctx, principal, &ficha).await?;
    // Se a IA leu algo novo depois da junção, fica como está.
    if atual.entidades == depois.entidades && depois.entidades != antes.entidades {
        gravar_entidades(tx, ctx, principal, antes.entidades.as_ref()).await?;
    }
    // Primeiro o principal solta o telefone do unido; só então o unido volta.
    acertar_principais(
        tx,
        ctx,
        principal,
        antes.telefone.as_deref(),
        antes.email.as_deref(),
    )
    .await?;
    if atual.ultima_interacao == depois.ultima_interacao {
        sqlx::query(
            "UPDATE oraculo_contato SET ultima_interacao = $3 WHERE tenant_id = $1 AND id = $2",
        )
        .bind(ctx.tenant_id)
        .bind(principal)
        .bind(antes.ultima_interacao)
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query(
        "UPDATE oraculo_contato c
            SET excluido_em = NULL, excluido_por_id = NULL, metadados = metadados - 'unido_a',
                ultima_interacao = GREATEST(c.ultima_interacao,
                    (SELECT MAX(a.data_ultima_mensagem)
                       FROM oraculo_atendimento a, contato_uniao u
                      WHERE a.tenant_id = $1 AND a.contato_id = $2
                        AND u.tenant_id = $1 AND u.id = $3
                        AND a.data_ultima_mensagem > u.criado_em))
          WHERE c.tenant_id = $1 AND c.id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(unido)
    .bind(uniao_id)
    .execute(&mut **tx)
    .await?;
    let (telefone, email): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT telefone, email FROM oraculo_contato WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(unido)
    .fetch_one(&mut **tx)
    .await?;
    acertar_principais(tx, ctx, unido, telefone.as_deref(), email.as_deref()).await?;
    for id in [principal, unido] {
        super::clientes::garantir_empresa_principal(tx, ctx, id).await?;
    }
    sem_espelho(tx, false).await?;

    sqlx::query(
        "UPDATE contato_uniao SET desfeita_em = NOW(), desfeita_por_id = NULLIF($3, 0)
          WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(uniao_id)
    .bind(ctx.user_id)
    .execute(&mut **tx)
    .await?;
    // A foto já serviu: não há por que guardar o dado pessoal.
    sqlx::query(
        "UPDATE contato_uniao_item SET antes = NULL, depois = NULL
          WHERE tenant_id = $1 AND uniao_id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(uniao_id)
    .execute(&mut **tx)
    .await?;
    gravar_distintos(tx, ctx, principal, unido, "desfazer").await?;
    tracing::Span::current().record("conversas", conversas);
    Ok(DesfechoReversao::Desfeita {
        principal_id: principal,
        unido_id: unido,
        campos_mantidos,
        conversas,
    })
}

async fn gravar_distintos(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    a: i32,
    b: i32,
    origem: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO contato_par
                (tenant_id, contato_menor_id, contato_maior_id, situacao, origem, criado_por_id)
         VALUES ($1, LEAST($2::int, $3::int), GREATEST($2::int, $3::int), 'distintos', $4,
                 NULLIF($5, 0))
         ON CONFLICT (tenant_id, contato_menor_id, contato_maior_id) DO UPDATE
            SET situacao = 'distintos', origem = EXCLUDED.origem,
                criado_por_id = EXCLUDED.criado_por_id, criado_em = NOW()",
    )
    .bind(ctx.tenant_id)
    .bind(a)
    .bind(b)
    .bind(origem)
    .bind(ctx.user_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// "Não são a mesma pessoa": a dupla não volta como sugestão. `false` = um dos
/// dois não existe neste tenant.
#[tracing::instrument(skip_all, fields(contato_a = a, contato_b = b))]
pub async fn marcar_distintos(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    a: i32,
    b: i32,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&ESCOPOS)?;
    if a == b || !travar_vivos(tx, ctx, [a, b]).await? {
        return Ok(false);
    }
    gravar_distintos(tx, ctx, a, b, "pessoa").await?;
    Ok(true)
}

/// As junções do tenant, da mais nova para a mais antiga.
#[tracing::instrument(skip_all)]
pub async fn listar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    limite: i64,
) -> Result<Vec<UniaoResumo>, DbError> {
    ctx.exigir_qualquer(&ESCOPOS)?;
    Ok(sqlx::query_as(
        "SELECT u.id, u.principal_id,
                COALESCE(NULLIF(btrim(p.nome_contato), ''),
                         NULLIF(btrim(p.nome_perfil_whatsapp), ''), '') AS principal_nome,
                COALESCE(NULLIF(btrim(s.nome_contato), ''),
                         NULLIF(btrim(s.nome_perfil_whatsapp), ''), '') AS unido_nome,
                u.conversas,
                EXTRACT(EPOCH FROM u.criado_em)::bigint AS criado_em,
                EXTRACT(EPOCH FROM u.criado_em + make_interval(days => $2))::bigint AS expira_em,
                COALESCE(NULLIF(q.email, ''), q.username, '')::text AS feita_por,
                u.desfeita_em IS NOT NULL AS desfeita,
                u.desfeita_em IS NULL AND p.excluido_em IS NULL
                    AND u.criado_em > NOW() - make_interval(days => $2)
                    AND EXISTS (SELECT 1 FROM contato_uniao_item i
                                 WHERE i.tenant_id = u.tenant_id AND i.uniao_id = u.id
                                   AND i.acao = 'ficha' AND i.antes IS NOT NULL)
                    AND NOT EXISTS (SELECT 1 FROM contato_uniao n
                                     WHERE n.tenant_id = u.tenant_id AND n.id > u.id
                                       AND n.desfeita_em IS NULL
                                       AND (n.principal_id IN (u.principal_id, u.unido_id)
                                            OR n.unido_id IN (u.principal_id, u.unido_id)))
                    AS pode_desfazer
           FROM contato_uniao u
           JOIN oraculo_contato p ON p.tenant_id = u.tenant_id AND p.id = u.principal_id
           JOIN oraculo_contato s ON s.tenant_id = u.tenant_id AND s.id = u.unido_id
           LEFT JOIN auth_user q ON q.id = u.criado_por_id
          WHERE u.tenant_id = $1
          ORDER BY u.criado_em DESC, u.id DESC
          LIMIT $3",
    )
    .bind(ctx.tenant_id)
    .bind(DIAS_PARA_DESFAZER)
    .bind(limite)
    .fetch_all(&mut **tx)
    .await?)
}

/// Duplas que podem ser a mesma pessoa, as fortes primeiro (D13). Nome ou
/// e-mail repetido em mais de 20 contatos é genérico e não conta: não identifica
/// ninguém e multiplicaria as duplas.
#[tracing::instrument(skip_all, fields(sugestoes = tracing::field::Empty))]
pub async fn sugerir(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    limite: i64,
) -> Result<Vec<Sugestao>, DbError> {
    ctx.exigir_qualquer(&ESCOPOS)?;
    let sugestoes: Vec<Sugestao> = sqlx::query_as(concat!(
        "WITH v AS MATERIALIZED (
             SELECT id, telefone,
                    btrim(regexp_replace(texto_de_busca(nome_contato), '\\s+', ' ', 'g')) AS nome
               FROM oraculo_contato WHERE tenant_id = $1 AND excluido_em IS NULL),
         -- As duplas saem de agrupamentos, e não de autojunções: logo depois de
         -- uma importação grande o banco ainda não tem estatística, e a
         -- autojunção virava uma varredura quadrática.
         nomes AS MATERIALIZED (
             SELECT nome, array_agg(id ORDER BY id) AS ids
               FROM v WHERE nome <> ''
              GROUP BY nome HAVING COUNT(*) BETWEEN 2 AND 20),
         mesmo_nome AS MATERIALIZED (
             SELECT n.nome, x.id AS a, y.id AS b
               FROM nomes n
              CROSS JOIN LATERAL unnest(n.ids) x(id)
              CROSS JOIN LATERAL unnest(n.ids) y(id)
              WHERE x.id < y.id),
         emails AS MATERIALIZED (
             SELECT array_agg(e.contato_id ORDER BY e.contato_id) AS ids
               FROM oraculo_contato_email e
              WHERE e.tenant_id = $1
                AND EXISTS (SELECT 1 FROM oraculo_contato c
                             WHERE c.tenant_id = $1 AND c.id = e.contato_id
                               AND c.excluido_em IS NULL)
              GROUP BY lower(btrim(e.email)) HAVING COUNT(*) BETWEEN 2 AND 20),
         mesmo_email AS MATERIALIZED (
             SELECT x.id AS a, y.id AS b,
                    COALESCE((SELECT btrim(regexp_replace(
                                     texto_de_busca(c.nome_contato), '\\s+', ' ', 'g'))
                                FROM oraculo_contato c
                               WHERE c.tenant_id = $1 AND c.id = x.id), '') AS nome_a,
                    COALESCE((SELECT btrim(regexp_replace(
                                     texto_de_busca(c.nome_contato), '\\s+', ' ', 'g'))
                                FROM oraculo_contato c
                               WHERE c.tenant_id = $1 AND c.id = y.id), '') AS nome_b
               FROM emails m
              CROSS JOIN LATERAL unnest(m.ids) x(id)
              CROSS JOIN LATERAL unnest(m.ids) y(id)
              WHERE x.id < y.id),
         achados (a, b, motivo, forte) AS (
             -- O número da coluna é de outro contato, na outra forma do celular.
             SELECT LEAST(v.id, t.dono), GREATEST(v.id, t.dono), 'mesmo_numero', TRUE
               FROM v
              CROSS JOIN LATERAL (
                    SELECT t.contato_id AS dono FROM oraculo_contato_telefone t
                     WHERE t.tenant_id = $1 AND t.excluido_em IS NULL AND t.tipo = 'telefone'
                       AND telefone_chave(t.telefone) = telefone_chave(v.telefone)
                     LIMIT 1) t
              WHERE t.dono <> v.id
             UNION ALL
             SELECT m.a, m.b, 'mesmo_nome_e_empresa', TRUE
               FROM mesmo_nome m
              WHERE EXISTS (SELECT 1 FROM oraculo_cliente_contatos x
                              JOIN oraculo_cliente_contatos y
                                ON y.tenant_id = x.tenant_id AND y.cliente_id = x.cliente_id
                               AND y.contato_id = m.b
                              JOIN oraculo_cliente l
                                ON l.tenant_id = x.tenant_id AND l.id = x.cliente_id
                               AND l.excluido_em IS NULL
                             WHERE x.tenant_id = $1 AND x.contato_id = m.a)
             UNION ALL
             SELECT m.a, m.b,
                    CASE WHEN m.combinam THEN 'mesmo_email' ELSE 'mesmo_email_nome_diferente' END,
                    m.combinam
               FROM (SELECT a, b, nome_a <> '' AND nome_b <> ''
                            AND (strpos(nome_a || ' ', nome_b || ' ') = 1
                                 OR strpos(nome_b || ' ', nome_a || ' ') = 1) AS combinam
                       FROM mesmo_email) m
             UNION ALL
             SELECT a, b, 'mesmo_nome', FALSE FROM mesmo_nome WHERE strpos(nome, ' ') > 0
             UNION ALL
             SELECT p.contato_menor_id, p.contato_maior_id, 'mesma_' || p.origem, TRUE
               FROM contato_par p
              WHERE p.tenant_id = $1 AND p.situacao = 'sugerido'),
         duplas AS (
             SELECT a, b, array_agg(DISTINCT motivo ORDER BY motivo) AS motivos,
                    bool_or(forte) AS forte
               FROM achados
              WHERE NOT EXISTS (SELECT 1 FROM contato_par p
                                 WHERE p.tenant_id = $1 AND p.situacao = 'distintos'
                                   AND p.contato_menor_id = achados.a
                                   AND p.contato_maior_id = achados.b)
              GROUP BY a, b),
         escolhidas AS (
             SELECT d.*, GREATEST(ca.ultima_interacao, cb.ultima_interacao) AS recente
               FROM duplas d
              CROSS JOIN LATERAL (
                    SELECT c.ultima_interacao FROM oraculo_contato c
                     WHERE c.tenant_id = $1 AND c.id = d.a AND c.excluido_em IS NULL
                     LIMIT 1) ca
              CROSS JOIN LATERAL (
                    SELECT c.ultima_interacao FROM oraculo_contato c
                     WHERE c.tenant_id = $1 AND c.id = d.b AND c.excluido_em IS NULL
                     LIMIT 1) cb
              ORDER BY d.forte DESC, recente DESC, d.a, d.b
              LIMIT $2)
         SELECT (SELECT ",
        contato_em_json!(),
        " FROM oraculo_contato c WHERE c.tenant_id = $1 AND c.id = e.a) AS a,
                (SELECT ",
        contato_em_json!(),
        " FROM oraculo_contato c WHERE c.tenant_id = $1 AND c.id = e.b) AS b,
                e.motivos, e.forte
           FROM escolhidas e
          ORDER BY e.forte DESC, e.recente DESC, e.a, e.b"
    ))
    .bind(ctx.tenant_id)
    .bind(limite)
    .fetch_all(&mut **tx)
    .await?;
    tracing::Span::current().record("sugestoes", sugestoes.len());
    Ok(sugestoes)
}

/// Apaga as fotos das junções de um contato que está sendo excluído, e das que
/// chegaram a ele por outras junções. Sem elas, não há mais o que desfazer.
pub(crate) async fn apagar_fotos_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<(), DbError> {
    sqlx::query(
        "WITH RECURSIVE cadeia AS (
             SELECT u.id, u.unido_id FROM contato_uniao u
              WHERE u.tenant_id = $1 AND u.principal_id = $2 AND u.desfeita_em IS NULL
             UNION
             SELECT u.id, u.unido_id FROM contato_uniao u
               JOIN cadeia c ON c.unido_id = u.principal_id
              WHERE u.tenant_id = $1 AND u.desfeita_em IS NULL)
         UPDATE contato_uniao_item i SET antes = NULL, depois = NULL
           FROM cadeia c
          WHERE i.tenant_id = $1 AND i.uniao_id = c.id
            AND (i.antes IS NOT NULL OR i.depois IS NOT NULL)",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Limpeza diária: apaga as fotos das junções que já não podem ser desfeitas,
/// de todos os tenants. Exige o pool administrativo.
pub async fn apagar_fotos_vencidas(pool: &sqlx::PgPool) -> Result<u64, DbError> {
    Ok(sqlx::query(
        "UPDATE contato_uniao_item i SET antes = NULL, depois = NULL
           FROM contato_uniao u
          WHERE u.tenant_id = i.tenant_id AND u.id = i.uniao_id
            AND u.criado_em <= NOW() - make_interval(days => $1)
            AND (i.antes IS NOT NULL OR i.depois IS NOT NULL)",
    )
    .bind(DIAS_PARA_DESFAZER)
    .execute(pool)
    .await?
    .rows_affected())
}
