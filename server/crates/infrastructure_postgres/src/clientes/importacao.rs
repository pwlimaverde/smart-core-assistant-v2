//! Motor comum da importação de contatos (plano 44, D1; a B2 reaproveita).
//!
//! A regra de cada item é a de `domain_contatos::classificar` (tabela B-D3);
//! aqui ficam só a leitura da base, a gravação numa transação e o desfazer.
//!
//! - Dois passos: a simulação só conta; a confirmação leva o `esperado` (o
//!   que a pessoa viu) e, se a recontagem divergir, nada é gravado.
//! - Uma transação, trava consultiva por tenant (dois lotes do mesmo tenant
//!   não se intercalam) e `tenant_id` explícito em toda consulta, além do RLS.
//! - Contato existente: muda o nome, com o anterior no histórico, e entram os
//!   números que faltam. IA, ativo, vínculo com cliente, número principal e
//!   lista branca nunca mudam.
//! - Se uma mensagem criar um dos números no meio do lote, o banco recusa e a
//!   transação volta inteira: quem chama refaz a prévia.
//! - Nada de nome ou telefone em log ou span (`skip_all`).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use domain_contatos::classificar::{classificar, Base, Contagens, ContatoVivo, Opcoes};
use domain_contatos::{ItemDeAgenda, NumeroDeAgenda};
use sqlx::{Postgres, Transaction};

use crate::{errors::DbError, security::RequestContext};

/// Teto de alterações por lote (B-D7).
pub const TETO_ALTERACOES: usize = domain_contatos::TETO_REGISTROS;

/// Prazo do "Desfazer" (B-D8).
pub const DIAS_PARA_DESFAZER: i32 = 30;

/// De onde vêm os itens do lote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FonteDoLote {
    /// Arquivo `.vcf`/`.csv` (D1). O conteúdo nunca é gravado; só o hash.
    Arquivo {
        formato: String,
        conteudo_sha256: String,
    },
    /// Agenda que o WhatsApp sincronizou com a conexão (B2).
    Agenda { instance_id: i32, gatilho: String },
}

impl FonteDoLote {
    /// `origem` gravada no lote, no contato criado e no histórico.
    pub fn origem(&self) -> &'static str {
        match self {
            FonteDoLote::Arquivo { .. } => "arquivo",
            FonteDoLote::Agenda { .. } => "agenda_whatsapp",
        }
    }

    pub fn gatilho(&self) -> &str {
        match self {
            FonteDoLote::Arquivo { .. } => "arquivo",
            FonteDoLote::Agenda { gatilho, .. } => gatilho,
        }
    }
}

/// O pedido de importação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PedidoDeImportacao {
    /// IA dos contatos NOVOS (B-D6: desligada por padrão na tela).
    pub ia_ativa: bool,
    /// B-D3a — não renomear contato ligado a cliente.
    pub nao_renomear_de_clientes: bool,
    pub simulacao: bool,
    /// O `a_aplicar` que a pessoa viu; obrigatório na confirmação.
    pub esperado: Option<i64>,
    /// Injetável para o teste ([`TETO_ALTERACOES`] em produção).
    pub teto: usize,
    /// O que só a leitura da fonte conhece (sem telefone, duplicados, só
    /// nome de perfil, grupos): somado às contagens do lote.
    pub contagens_da_fonte: Contagens,
}

/// O que aconteceu com o pedido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoImportacao {
    /// Só contou.
    Simulado(Contagens),
    /// A contagem mudou entre a prévia e a confirmação: nada foi gravado.
    Divergente(Contagens),
    /// Gravou o lote (pode ser vazio: confirmação com zero alterações).
    Aplicado {
        contagens: Contagens,
        importacao_id: i32,
        criados: i64,
        renomeados: i64,
        /// Números acrescentados a contatos que já existiam.
        numeros: i64,
    },
}

/// Um lote na lista de importações da tela.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ImportacaoResumo {
    pub id: i32,
    pub criado_em: DateTime<Utc>,
    pub origem: String,
    pub gatilho: String,
    pub criados: i64,
    pub renomeados: i64,
    /// Contatos criados pelo lote que o desfazer ainda pode apagar.
    pub removiveis: i64,
    /// Números acrescentados a contatos que já existiam.
    pub numeros: i64,
    /// Desses, os que o desfazer ainda pode tirar.
    pub numeros_removiveis: i64,
    pub desfeita: bool,
    pub pode_desfazer: bool,
}

/// O que aconteceu com o pedido de desfazer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesfechoDesfazer {
    /// Lote inexistente ou de outro tenant.
    NaoEncontrado,
    JaDesfeita,
    ForaDoPrazo,
    /// Nenhum contato criado nem número acrescentado pelo lote pode sair (lote
    /// que só renomeou, ou todos já conversaram, viraram cliente ou estão na
    /// lista branca).
    NadaADesfazer,
    Desfeita {
        removidos: i64,
        mantidos: i64,
        numeros_removidos: i64,
    },
}

/// Contato criado por um lote que o desfazer pode apagar: nunca conversou,
/// não está ligado a cliente, não tem número ignorado (B-D8) e não ganhou
/// número nem recebeu outro contato depois do lote (plano 47). Para
/// consultas sobre `oraculo_contato c`, com `$1` = tenant e `$lote` = a
/// expressão SQL do id do lote.
macro_rules! removivel_do_lote {
    ($lote:literal) => {
        concat!(
            "c.tenant_id = $1 AND c.importacao_id = ",
            $lote,
            "
               AND c.origem IN ('agenda_whatsapp', 'arquivo')
               AND c.excluido_em IS NULL
               AND NOT EXISTS (SELECT 1 FROM oraculo_atendimento a
                                WHERE a.tenant_id = c.tenant_id AND a.contato_id = c.id)
               AND NOT EXISTS (SELECT 1 FROM oraculo_cliente_contatos cc
                                WHERE cc.tenant_id = c.tenant_id AND cc.contato_id = c.id)
               AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone nd
                                WHERE nd.tenant_id = c.tenant_id AND nd.contato_id = c.id
                                  AND nd.excluido_em IS NULL AND NOT nd.principal
                                  AND nd.importacao_id IS DISTINCT FROM c.importacao_id)
               AND NOT EXISTS (SELECT 1 FROM contato_uniao un
                                WHERE un.tenant_id = c.tenant_id AND un.desfeita_em IS NULL
                                  AND un.principal_id = c.id)
               AND NOT ",
            crate::contato_com_numero_ignorado!()
        )
    };
}

/// Número que um lote acrescentou a um contato que já existia e que o desfazer
/// pode tirar: não virou o principal, não tem conversa, não é ignorado e não
/// chegou por uma junção (o desfazer dela precisa dele). Para
/// consultas sobre `oraculo_contato_telefone n` e `oraculo_contato c`, com
/// `$1` = tenant.
macro_rules! numero_removivel_do_lote {
    ($lote:literal) => {
        concat!(
            "n.tenant_id = $1 AND n.importacao_id = ",
            $lote,
            "
               AND n.excluido_em IS NULL AND NOT n.principal
               AND c.tenant_id = $1 AND c.id = n.contato_id AND c.excluido_em IS NULL
               AND c.importacao_id IS DISTINCT FROM n.importacao_id
               AND NOT EXISTS (SELECT 1 FROM contato_uniao_item i
                                 JOIN contato_uniao un
                                   ON un.tenant_id = i.tenant_id AND un.id = i.uniao_id
                                WHERE i.tenant_id = n.tenant_id AND i.linha_id = n.id
                                  AND i.tabela = 'oraculo_contato_telefone'
                                  AND un.desfeita_em IS NULL)
               AND NOT EXISTS (SELECT 1 FROM oraculo_atendimento a
                                WHERE a.tenant_id = c.tenant_id AND a.contato_id = c.id
                                  AND telefone_chave(COALESCE(a.telefone_conversa, c.telefone))
                                      = telefone_chave(n.telefone))
               AND NOT ",
            crate::numero_na_lista_branca!("n.telefone")
        )
    };
}

/// Colunas para o `UNNEST` dos números de um lote, com o dono de cada um.
struct NumerosDoLote<'a, D> {
    donos: Vec<D>,
    telefones: Vec<&'a str>,
    rotulos: Vec<&'a str>,
}

impl<D> Default for NumerosDoLote<'_, D> {
    fn default() -> Self {
        Self {
            donos: Vec::new(),
            telefones: Vec::new(),
            rotulos: Vec::new(),
        }
    }
}

impl<'a, D: Copy> NumerosDoLote<'a, D> {
    fn juntar(&mut self, dono: D, numeros: &'a [NumeroDeAgenda]) -> Result<(), DbError> {
        for n in numeros {
            DbError::exigir_telefone_canonico(&n.telefone)?;
            self.donos.push(dono);
            self.telefones.push(n.telefone.as_str());
            self.rotulos.push(n.rotulo);
        }
        Ok(())
    }
}

/// Simula ou aplica um lote de importação. Ver o cabeçalho do módulo.
#[tracing::instrument(
    skip_all,
    name = "contatos.importar",
    fields(
        origem = fonte.origem(),
        simulacao = pedido.simulacao,
        itens = itens.len(),
        novos = tracing::field::Empty,
        nomes_a_atualizar = tracing::field::Empty,
        aplicado = tracing::field::Empty,
    )
)]
pub async fn aplicar_itens(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    fonte: &FonteDoLote,
    itens: &[ItemDeAgenda],
    pedido: PedidoDeImportacao,
) -> Result<DesfechoImportacao, DbError> {
    ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;

    // A trava vem antes da leitura: a contagem que decide é a que vale até a
    // gravação, sem outro lote do mesmo tenant no meio.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('importacao:' || $1::text))")
        .bind(ctx.tenant_id)
        .execute(&mut **tx)
        .await?;

    let limpos = sem_lids_conhecidos(tx, ctx, itens).await?;
    let itens = limpos.as_ref().map_or(itens, |(i, _)| i.as_slice());
    let base = carregar_base(tx, ctx, itens).await?;
    let mut plano = classificar(
        itens,
        &base,
        &Opcoes {
            nao_renomear_de_clientes: pedido.nao_renomear_de_clientes,
            teto: pedido.teto,
        },
    );
    plano.contagens.somar_da_fonte(&pedido.contagens_da_fonte);
    if let Some((_, tirados)) = &limpos {
        plano.contagens.sem_telefone += tirados.sem_telefone;
        plano.contagens.numeros_ignorados += tirados.numeros_ignorados;
    }
    let span = tracing::Span::current();
    span.record("novos", plano.contagens.novos);
    span.record("nomes_a_atualizar", plano.contagens.nomes_a_atualizar);

    if pedido.simulacao {
        span.record("aplicado", false);
        return Ok(DesfechoImportacao::Simulado(plano.contagens));
    }
    if pedido.esperado != Some(plano.contagens.a_aplicar()) {
        span.record("aplicado", false);
        return Ok(DesfechoImportacao::Divergente(plano.contagens));
    }

    let (instance_id, formato, sha) = match fonte {
        FonteDoLote::Arquivo {
            formato,
            conteudo_sha256,
        } => (None, Some(formato.as_str()), Some(conteudo_sha256.as_str())),
        FonteDoLote::Agenda { instance_id, .. } => (Some(*instance_id), None, None),
    };
    let contagens_json = serde_json::to_value(plano.contagens)
        .map_err(|e| DbError::ConfigError(format!("contagens do lote: {e}")))?;
    let importacao_id: i32 = sqlx::query_scalar(
        r#"INSERT INTO contato_importacao
               (tenant_id, origem, gatilho, instance_id, formato, conteudo_sha256,
                criado_por_id, contagens, ia_ativa)
           VALUES ($1, $2, $3, $4, $5, $6, NULLIF($7, 0), $8, $9)
        RETURNING id"#,
    )
    .bind(ctx.tenant_id)
    .bind(fonte.origem())
    .bind(fonte.gatilho())
    .bind(instance_id)
    .bind(formato)
    .bind(sha)
    .bind(ctx.user_id)
    .bind(contagens_json)
    .bind(pedido.ia_ativa)
    .fetch_one(&mut **tx)
    .await?;

    let mut criados = 0i64;
    if !plano.criar.is_empty() {
        // Os números de cada contato vêm com o principal na frente.
        let (mut principais, mut rotulos, mut nomes) = (Vec::new(), Vec::new(), Vec::new());
        let mut outros = NumerosDoLote::default();
        for item in &plano.criar {
            let Some((principal, demais)) = item.numeros.split_first() else {
                continue;
            };
            // Trava do telefone: o lote inteiro é recusado (transação) se um
            // único número não estiver na forma canônica, em vez de gravá-lo.
            DbError::exigir_telefone_canonico(&principal.telefone)?;
            principais.push(principal.telefone.as_str());
            rotulos.push(principal.rotulo);
            nomes.push(item.nome.as_str());
            outros.juntar(principal.telefone.as_str(), demais)?;
        }
        // ON CONFLICT: um contato criado por mensagem entre a leitura e a
        // gravação fica como está (e não é contado como criado).
        let ids: Vec<i32> = sqlx::query_scalar(
            r#"INSERT INTO oraculo_contato
                   (tenant_id, telefone, nome_contato, ia_ativa, origem, importacao_id)
               SELECT $1, t.telefone, NULLIF(t.nome, ''), $4, $5, $6
                 FROM UNNEST($2::text[], $3::text[]) AS t(telefone, nome)
               ON CONFLICT (tenant_id, telefone) WHERE excluido_em IS NULL DO NOTHING
            RETURNING id"#,
        )
        .bind(ctx.tenant_id)
        .bind(&principais)
        .bind(&nomes)
        .bind(pedido.ia_ativa)
        .bind(fonte.origem())
        .bind(importacao_id)
        .fetch_all(&mut **tx)
        .await?;
        criados = i64::try_from(ids.len()).unwrap_or(i64::MAX);

        // O principal nasce pelo gatilho da coluna, que não conhece o rótulo.
        sqlx::query(
            r#"UPDATE oraculo_contato_telefone n SET rotulo = t.rotulo
                 FROM UNNEST($2::text[], $3::text[]) AS t(telefone, rotulo)
                 JOIN oraculo_contato c
                   ON c.tenant_id = $1 AND c.importacao_id = $4 AND c.telefone = t.telefone
                WHERE n.tenant_id = $1 AND n.contato_id = c.id AND n.principal
                  AND n.excluido_em IS NULL AND n.rotulo <> t.rotulo"#,
        )
        .bind(ctx.tenant_id)
        .bind(&principais)
        .bind(&rotulos)
        .bind(importacao_id)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            r#"INSERT INTO oraculo_contato_telefone
                   (tenant_id, contato_id, telefone, rotulo, tipo, origem, importacao_id,
                    criado_por_id)
               SELECT $1, c.id, t.telefone, t.rotulo,
                      CASE WHEN length(t.telefone) >= 14 THEN 'indefinido' ELSE 'telefone' END,
                      $5, $6, NULLIF($7, 0)
                 FROM UNNEST($2::text[], $3::text[], $4::text[]) AS t(principal, telefone, rotulo)
                 JOIN oraculo_contato c
                   ON c.tenant_id = $1 AND c.importacao_id = $6 AND c.telefone = t.principal"#,
        )
        .bind(ctx.tenant_id)
        .bind(&outros.donos)
        .bind(&outros.telefones)
        .bind(&outros.rotulos)
        .bind(fonte.origem())
        .bind(importacao_id)
        .bind(ctx.user_id)
        .execute(&mut **tx)
        .await?;
    }

    // Uma junção ou exclusão simultânea pode tirar de cena um destes contatos.
    // Travados aqui, em ordem de id, as instruções seguintes já leem quem ficou
    // vivo, e nenhum número novo nasce preso a um contato excluído.
    let alterados: Vec<i32> = plano
        .acrescentar
        .iter()
        .map(|a| a.contato_id)
        .chain(plano.renomear.iter().map(|r| r.contato_id))
        .collect();
    if !alterados.is_empty() {
        sqlx::query(
            "SELECT id FROM oraculo_contato
              WHERE tenant_id = $1 AND id = ANY($2::int[]) AND excluido_em IS NULL
              ORDER BY id FOR UPDATE",
        )
        .bind(ctx.tenant_id)
        .bind(&alterados)
        .execute(&mut **tx)
        .await?;
    }

    let mut numeros = 0i64;
    if !plano.acrescentar.is_empty() {
        let mut novos = NumerosDoLote::default();
        for a in &plano.acrescentar {
            novos.juntar(a.contato_id, &a.numeros)?;
        }
        numeros = sqlx::query(
            r#"INSERT INTO oraculo_contato_telefone
                   (tenant_id, contato_id, telefone, rotulo, tipo, origem, importacao_id,
                    criado_por_id)
               SELECT $1, c.id, t.telefone, t.rotulo,
                      CASE WHEN length(t.telefone) >= 14 THEN 'indefinido' ELSE 'telefone' END,
                      $5, $6, NULLIF($7, 0)
                 FROM UNNEST($2::int[], $3::text[], $4::text[]) AS t(contato, telefone, rotulo)
                 JOIN oraculo_contato c
                   ON c.tenant_id = $1 AND c.id = t.contato AND c.excluido_em IS NULL"#,
        )
        .bind(ctx.tenant_id)
        .bind(&novos.donos)
        .bind(&novos.telefones)
        .bind(&novos.rotulos)
        .bind(fonte.origem())
        .bind(importacao_id)
        .bind(ctx.user_id)
        .execute(&mut **tx)
        .await?
        .rows_affected() as i64;
    }

    let mut renomeados = 0i64;
    if !plano.renomear.is_empty() {
        let ids: Vec<i32> = plano.renomear.iter().map(|r| r.contato_id).collect();
        let nomes: Vec<&str> = plano
            .renomear
            .iter()
            .map(|r| r.nome_novo.as_str())
            .collect();
        // O nome anterior é lido do banco na mesma instrução: é o que estava
        // gravado de fato, não o que a leitura viu.
        sqlx::query(
            r#"INSERT INTO contato_nome_historico
                   (tenant_id, contato_id, nome_anterior, nome_novo, origem,
                    importacao_id, alterado_por_id)
               SELECT $1, c.id, c.nome_contato, t.nome, $4, $5, NULLIF($6, 0)
                 FROM UNNEST($2::int[], $3::text[]) AS t(id, nome)
                 JOIN oraculo_contato c
                   ON c.tenant_id = $1 AND c.id = t.id AND c.excluido_em IS NULL
                WHERE c.nome_contato IS DISTINCT FROM t.nome"#,
        )
        .bind(ctx.tenant_id)
        .bind(&ids)
        .bind(&nomes)
        .bind(fonte.origem())
        .bind(importacao_id)
        .bind(ctx.user_id)
        .execute(&mut **tx)
        .await?;
        renomeados = sqlx::query(
            r#"UPDATE oraculo_contato c
                  SET nome_contato = t.nome
                 FROM UNNEST($2::int[], $3::text[]) AS t(id, nome)
                WHERE c.tenant_id = $1 AND c.id = t.id AND c.excluido_em IS NULL
                  AND c.nome_contato IS DISTINCT FROM t.nome"#,
        )
        .bind(ctx.tenant_id)
        .bind(&ids)
        .bind(&nomes)
        .execute(&mut **tx)
        .await?
        .rows_affected() as i64;
    }

    sqlx::query(
        r#"UPDATE contato_importacao
              SET contagens = contagens || jsonb_build_object('criados', $3::bigint,
                                                              'renomeados', $4::bigint,
                                                              'numeros', $5::bigint)
            WHERE tenant_id = $1 AND id = $2"#,
    )
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .bind(criados)
    .bind(renomeados)
    .bind(numeros)
    .execute(&mut **tx)
    .await?;

    span.record("aplicado", true);
    Ok(DesfechoImportacao::Aplicado {
        contagens: plano.contagens,
        importacao_id,
        criados,
        renomeados,
        numeros,
    })
}

/// Os itens sem os "números" que são o LID de alguém já conhecido: a planilha
/// trouxe o identificador do WhatsApp na coluna do telefone. Gravá-lo criaria um
/// segundo contato da mesma pessoa. O número que um contato já tem fica. `None`
/// = nada a tirar. O item que perde todos os números conta como sem telefone.
async fn sem_lids_conhecidos(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    itens: &[ItemDeAgenda],
) -> Result<Option<(Vec<ItemDeAgenda>, Contagens)>, DbError> {
    let numeros: Vec<&str> = itens
        .iter()
        .flat_map(|i| &i.numeros)
        .map(|n| n.telefone.as_str())
        .collect();
    let lids: HashSet<String> = sqlx::query_scalar(
        "SELECT DISTINCT w.lid::text FROM whatsapp_contact w
          WHERE w.tenant_id = $1 AND w.lid = ANY($2::text[])
            AND w.jid <> w.lid AND w.jid ~ '^[0-9]{8,15}$'
            AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone t
                             WHERE t.tenant_id = $1 AND t.telefone = w.lid
                               AND t.excluido_em IS NULL)",
    )
    .bind(ctx.tenant_id)
    .bind(&numeros)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    if lids.is_empty() {
        return Ok(None);
    }
    let mut tirados = Contagens::default();
    let mut limpos = Vec::with_capacity(itens.len());
    for item in itens {
        let mut item = item.clone();
        let antes = item.numeros.len();
        item.numeros.retain(|n| !lids.contains(&n.telefone));
        if antes > 0 && item.numeros.is_empty() {
            tirados.sem_telefone += 1;
            continue;
        }
        tirados.numeros_ignorados += (antes - item.numeros.len()) as i64;
        limpos.push(item);
    }
    Ok(Some((limpos, tirados)))
}

/// Lê o que o banco tem para todas as formas dos números do lote.
async fn carregar_base(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    itens: &[ItemDeAgenda],
) -> Result<Base, DbError> {
    let formas: Vec<String> = itens
        .iter()
        .flat_map(|i| &i.numeros)
        .flat_map(|n| domain_whatsapp::telefone::variantes(&n.telefone))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if formas.is_empty() {
        return Ok(Base::default());
    }
    let vivos = sqlx::query_as::<_, LinhaDeContatoVivo>(concat!(
        "SELECT c.id, n.telefone, n.principal, c.nome_contato,
                EXISTS (SELECT 1 FROM oraculo_cliente_contatos cc
                         WHERE cc.tenant_id = c.tenant_id AND cc.contato_id = c.id) AS vinculado,
                ",
        crate::numero_na_lista_branca!("n.telefone"),
        " AS na_lista,
                (SELECT COUNT(*) FROM oraculo_contato_telefone q
                  WHERE q.tenant_id = c.tenant_id AND q.contato_id = c.id
                    AND q.excluido_em IS NULL) AS total_de_numeros
           FROM oraculo_contato c
           JOIN (SELECT t.contato_id, t.telefone, t.principal
                   FROM oraculo_contato_telefone t
                  WHERE t.tenant_id = $1 AND t.excluido_em IS NULL
                    AND t.telefone = ANY($2::text[])
                 UNION ALL
                 -- Contato antigo sem linha própria; o dono do número vale mais.
                 SELECT o.id, o.telefone, TRUE
                   FROM oraculo_contato o
                  WHERE o.tenant_id = $1 AND o.excluido_em IS NULL
                    AND o.telefone = ANY($2::text[])
                    AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone d
                                     WHERE d.tenant_id = o.tenant_id AND d.excluido_em IS NULL
                                       AND telefone_chave(d.telefone)
                                           = telefone_chave(o.telefone))) n
             ON n.contato_id = c.id
          WHERE c.tenant_id = $1 AND c.excluido_em IS NULL"
    ))
    .bind(ctx.tenant_id)
    .bind(&formas)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .filter_map(|l| {
        l.telefone.map(|telefone| ContatoVivo {
            id: l.id,
            telefone,
            principal: l.principal,
            nome: l.nome_contato,
            vinculado_a_cliente: l.vinculado,
            na_lista_branca: l.na_lista,
            total_de_numeros: l.total_de_numeros,
        })
    })
    .collect();
    let telefones_excluidos: Vec<String> = sqlx::query_scalar(
        r#"SELECT telefone FROM oraculo_contato
            WHERE tenant_id = $1 AND excluido_em IS NOT NULL
              AND telefone = ANY($2::text[])
           UNION
           SELECT t.telefone FROM oraculo_contato_telefone t
             JOIN oraculo_contato c ON c.id = t.contato_id AND c.tenant_id = t.tenant_id
            WHERE t.tenant_id = $1 AND c.excluido_em IS NOT NULL
              AND t.telefone = ANY($2::text[])"#,
    )
    .bind(ctx.tenant_id)
    .bind(&formas)
    .fetch_all(&mut **tx)
    .await?;
    let telefones_na_lista: Vec<String> = sqlx::query_scalar(
        r#"SELECT phone_number FROM whatsapp_whitelist
            WHERE tenant_id = $1 AND active AND excluido_em IS NULL
              AND phone_number = ANY($2::text[])"#,
    )
    .bind(ctx.tenant_id)
    .bind(&formas)
    .fetch_all(&mut **tx)
    .await?;
    Ok(Base {
        vivos,
        telefones_excluidos,
        telefones_na_lista,
    })
}

#[derive(sqlx::FromRow)]
struct LinhaDeImportacao {
    id: i32,
    criado_em: DateTime<Utc>,
    origem: String,
    gatilho: String,
    criados: i64,
    renomeados: i64,
    removiveis: i64,
    numeros: i64,
    numeros_removiveis: i64,
    desfeita: bool,
    no_prazo: bool,
}

#[derive(sqlx::FromRow)]
struct LinhaDeContatoVivo {
    id: i32,
    telefone: Option<String>,
    principal: bool,
    nome_contato: Option<String>,
    vinculado: bool,
    na_lista: bool,
    total_de_numeros: i64,
}

/// Os lotes do tenant, mais recentes primeiro (sincronização e arquivo).
#[tracing::instrument(skip_all)]
pub async fn listar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    limite: i64,
) -> Result<Vec<ImportacaoResumo>, DbError> {
    ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;
    let linhas = sqlx::query_as::<_, LinhaDeImportacao>(concat!(
        "SELECT i.id, i.criado_em, i.origem, i.gatilho,
                COALESCE((i.contagens->>'criados')::bigint, 0) AS criados,
                COALESCE((i.contagens->>'renomeados')::bigint, 0) AS renomeados,
                (SELECT COUNT(*) FROM oraculo_contato c WHERE ",
        removivel_do_lote!("i.id"),
        ") AS removiveis,
                COALESCE((i.contagens->>'numeros')::bigint, 0) AS numeros,
                (SELECT COUNT(*) FROM oraculo_contato_telefone n, oraculo_contato c WHERE ",
        numero_removivel_do_lote!("i.id"),
        ") AS numeros_removiveis,
                i.desfeita_em IS NOT NULL AS desfeita,
                i.criado_em > NOW() - make_interval(days => $2) AS no_prazo
           FROM contato_importacao i
          WHERE i.tenant_id = $1
          ORDER BY i.criado_em DESC, i.id DESC
          LIMIT $3"
    ))
    .bind(ctx.tenant_id)
    .bind(DIAS_PARA_DESFAZER)
    .bind(limite)
    .fetch_all(&mut **tx)
    .await?;
    Ok(linhas
        .into_iter()
        .map(|l| ImportacaoResumo {
            pode_desfazer: !l.desfeita && l.no_prazo && l.removiveis + l.numeros_removiveis > 0,
            id: l.id,
            criado_em: l.criado_em,
            origem: l.origem,
            gatilho: l.gatilho,
            criados: l.criados,
            renomeados: l.renomeados,
            removiveis: l.removiveis,
            numeros: l.numeros,
            numeros_removiveis: l.numeros_removiveis,
            desfeita: l.desfeita,
        })
        .collect())
}

/// Desfaz um lote: apaga (DELETE) só os contatos que ele criou e os números que
/// ele acrescentou a outros contatos, enquanto ainda são removíveis. Nunca reverte nome (o histórico fica para correção
/// manual). Recusa depois de [`DIAS_PARA_DESFAZER`] dias.
#[tracing::instrument(skip_all, fields(importacao_id = importacao_id))]
pub async fn desfazer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    importacao_id: i32,
) -> Result<DesfechoDesfazer, DbError> {
    ctx.exigir_qualquer(&["operacional:admin", "tenant:admin"])?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('importacao:' || $1::text))")
        .bind(ctx.tenant_id)
        .execute(&mut **tx)
        .await?;

    let lote = sqlx::query_as::<_, (bool, bool)>(
        r#"SELECT desfeita_em IS NOT NULL,
                  criado_em > NOW() - make_interval(days => $3)
             FROM contato_importacao
            WHERE tenant_id = $1 AND id = $2
              FOR UPDATE"#,
    )
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .bind(DIAS_PARA_DESFAZER)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((desfeita, no_prazo)) = lote else {
        return Ok(DesfechoDesfazer::NaoEncontrado);
    };
    if desfeita {
        return Ok(DesfechoDesfazer::JaDesfeita);
    }
    if !no_prazo {
        return Ok(DesfechoDesfazer::ForaDoPrazo);
    }

    // Primeiro trava as linhas, depois apaga em outro comando: assim a condição
    // enxerga a conversa que uma mensagem abriu enquanto se esperava a trava.
    sqlx::query(concat!(
        "SELECT c.id FROM oraculo_contato c WHERE ",
        removivel_do_lote!("$2"),
        " ORDER BY c.id FOR UPDATE OF c"
    ))
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .execute(&mut **tx)
    .await?;
    let removidos = sqlx::query(concat!(
        "DELETE FROM oraculo_contato c WHERE ",
        removivel_do_lote!("$2")
    ))
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .execute(&mut **tx)
    .await?
    .rows_affected() as i64;
    // O mesmo, para os números: primeiro as linhas dos contatos, depois o DELETE.
    sqlx::query(
        "SELECT c.id FROM oraculo_contato c
          WHERE c.tenant_id = $1
            AND c.id IN (SELECT n.contato_id FROM oraculo_contato_telefone n
                          WHERE n.tenant_id = $1 AND n.importacao_id = $2
                            AND n.excluido_em IS NULL)
          ORDER BY c.id FOR UPDATE",
    )
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .execute(&mut **tx)
    .await?;
    let numeros_removidos = sqlx::query(concat!(
        "DELETE FROM oraculo_contato_telefone n USING oraculo_contato c WHERE ",
        numero_removivel_do_lote!("$2")
    ))
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .execute(&mut **tx)
    .await?
    .rows_affected() as i64;
    if removidos + numeros_removidos == 0 {
        return Ok(DesfechoDesfazer::NadaADesfazer);
    }
    let mantidos: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM oraculo_contato
            WHERE tenant_id = $1 AND importacao_id = $2 AND excluido_em IS NULL"#,
    )
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        r#"UPDATE contato_importacao
              SET desfeita_em = NOW(), desfeita_por_id = NULLIF($3, 0)
            WHERE tenant_id = $1 AND id = $2"#,
    )
    .bind(ctx.tenant_id)
    .bind(importacao_id)
    .bind(ctx.user_id)
    .execute(&mut **tx)
    .await?;
    Ok(DesfechoDesfazer::Desfeita {
        removidos,
        mantidos,
        numeros_removidos,
    })
}
