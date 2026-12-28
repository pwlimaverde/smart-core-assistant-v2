//! Fila da reanálise de mídia: o que chegou do cliente, continua guardado e
//! ficou sem descrição porque a IA falhou na hora.
//!
//! Consultas sem macro, para não depender do cache offline do sqlx.

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{errors::DbError, security::RequestContext};

/// Quantas tentativas uma mídia tem antes de virar falha definitiva.
pub const MAX_TENTATIVAS: i16 = 5;

/// Minutos entre a tentativa `n` (a partir da 1ª) e a seguinte. A primeira
/// espera, de 15 minutos depois da mensagem, está na consulta da reserva: antes
/// disso a análise normal ainda pode estar em curso (fila, download, IA).
const ESPERAS_MIN: [i32; 4] = [30, 2 * 60, 12 * 60, 24 * 60];

/// Por quanto tempo a mídia reservada fica fora do alcance de outra réplica.
/// Folga sobre o pior caso de um lote; se o worker cair, ela volta sozinha.
const RESERVA_MIN: i32 = 20;

/// Mídia reservada para uma tentativa.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct MidiaSemAnalise {
    pub id: i32,
    pub tenant_id: Uuid,
    pub atendimento_id: i32,
    /// `audio` | `imagem` | `video`.
    pub tipo: String,
    pub arquivo_midia: String,
    pub mimetype_midia: Option<String>,
}

/// Desfecho de uma tentativa. Sem `Debug`: o texto é conteúdo do cliente.
#[derive(Clone)]
pub enum ResultadoReanalise {
    Analisada {
        analise: String,
        resumo: String,
    },
    /// Conta como tentativa; `definitiva` encerra na hora.
    Falhou {
        motivo: String,
        definitiva: bool,
    },
    /// Não conta: a causa não é da mídia (falta de crédito, chave recusada,
    /// transcrição desligada). Adia junto toda a fila da empresa nesses `tipos`,
    /// que falharia igual, sem segurar a fila das outras empresas.
    Adiada {
        motivo: String,
        minutos: i32,
        tipos: Vec<String>,
    },
}

/// Reserva até `limite` mídias, das mais antigas às mais novas.
///
/// Varredura CROSS-TENANT (scheduler): exige pool com BYPASSRLS. `SKIP LOCKED` e
/// a reserva por tempo impedem duas réplicas na mesma mídia. A que já passou da
/// retenção fica de fora: a purga pode apagar o arquivo a qualquer momento.
#[tracing::instrument(skip_all, fields(limite = limite))]
pub async fn reservar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    limite: i64,
    tipos: &[String],
    idade_max_dias: i32,
) -> Result<Vec<MidiaSemAnalise>, DbError> {
    ctx.exigir_qualquer(&["operacional:admin"])?;
    let mut reservadas: Vec<MidiaSemAnalise> = sqlx::query_as(
        r#"WITH fila AS (
               SELECT m.id
               FROM oraculo_mensagem m
               LEFT JOIN tenants_subscription s ON s.tenant_id = m.tenant_id
               LEFT JOIN tenants_plan p ON p.id = s.plan_id
               WHERE m.arquivo_midia IS NOT NULL
                 AND m.midia_purgada_em IS NULL
                 AND COALESCE(m.analise_midia, '') = ''
                 AND m.tipo IN ('audio', 'imagem', 'video')
                 AND m.tipo = ANY($2)
                 AND m.remetente NOT IN ('atendente', 'bot')
                 AND m.midia_analise_estado IS DISTINCT FROM 'falhou'
                 AND COALESCE(m.midia_analise_proxima_em,
                              m.timestamp + INTERVAL '15 minutes') <= NOW()
                 AND m.timestamp >= NOW() - make_interval(days => COALESCE(p.retention_days, $3))
               ORDER BY m.timestamp
               LIMIT $1
               FOR UPDATE OF m SKIP LOCKED
           )
           UPDATE oraculo_mensagem m
           SET midia_analise_estado = 'pendente',
               midia_analise_proxima_em = NOW() + make_interval(mins => $4)
           FROM fila
           WHERE m.id = fila.id
           RETURNING m.id, m.tenant_id, m.atendimento_id, m.tipo, m.arquivo_midia,
                     m.mimetype_midia"#,
    )
    .bind(limite)
    .bind(tipos)
    .bind(idade_max_dias)
    .bind(RESERVA_MIN)
    .fetch_all(&mut **tx)
    .await?;
    // O `RETURNING` não promete ordem.
    reservadas.sort_by_key(|m| m.id);
    Ok(reservadas)
}

/// Grava o desfecho e devolve o estado da mídia (`reanalisada` | `pendente` |
/// `falhou`). `None` = nada mudou: a mensagem já tem análise, foi purgada ou não
/// é deste tenant. Uma análise que já existe nunca é sobrescrita.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, mensagem_id = mensagem_id))]
pub async fn registrar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    mensagem_id: i32,
    resultado: &ResultadoReanalise,
) -> Result<Option<String>, DbError> {
    ctx.exigir_qualquer(&["operacional:admin"])?;
    let estado: Option<(String,)> = match resultado {
        ResultadoReanalise::Analisada { analise, resumo } => {
            sqlx::query_as(
                r#"UPDATE oraculo_mensagem
                   SET analise_midia = $3,
                       resumo_midia = COALESCE(NULLIF($4, ''), resumo_midia),
                       midia_analise_estado = 'reanalisada',
                       midia_analise_tentativas = midia_analise_tentativas + 1,
                       midia_analise_proxima_em = NULL,
                       midia_analise_motivo = NULL
                   WHERE tenant_id = $1 AND id = $2
                     AND midia_purgada_em IS NULL AND COALESCE(analise_midia, '') = ''
                   RETURNING midia_analise_estado"#,
            )
            .bind(ctx.tenant_id)
            .bind(mensagem_id)
            .bind(analise)
            .bind(resumo)
            .fetch_optional(&mut **tx)
            .await?
        }
        ResultadoReanalise::Falhou { motivo, definitiva } => {
            sqlx::query_as(
                r#"UPDATE oraculo_mensagem
                   SET midia_analise_tentativas = midia_analise_tentativas + 1,
                       midia_analise_motivo = LEFT($3, 40),
                       midia_analise_estado = CASE
                           WHEN $4 OR midia_analise_tentativas + 1 >= $5 THEN 'falhou'
                           ELSE 'pendente'
                       END,
                       midia_analise_proxima_em = CASE
                           WHEN $4 OR midia_analise_tentativas + 1 >= $5 THEN NULL
                           ELSE NOW() + make_interval(
                               mins => ($6::int[])[midia_analise_tentativas + 1])
                       END
                   WHERE tenant_id = $1 AND id = $2
                     AND midia_purgada_em IS NULL AND COALESCE(analise_midia, '') = ''
                   RETURNING midia_analise_estado"#,
            )
            .bind(ctx.tenant_id)
            .bind(mensagem_id)
            .bind(motivo)
            .bind(definitiva)
            .bind(MAX_TENTATIVAS)
            .bind(&ESPERAS_MIN[..])
            .fetch_optional(&mut **tx)
            .await?
        }
        ResultadoReanalise::Adiada {
            motivo,
            minutos,
            tipos,
        } => {
            let adiadas = sqlx::query(
                r#"UPDATE oraculo_mensagem
                   SET midia_analise_motivo = LEFT($3, 40),
                       midia_analise_estado = 'pendente',
                       midia_analise_proxima_em = NOW() + make_interval(mins => $4)
                   WHERE tenant_id = $1 AND (id = $2 OR tipo = ANY($5))
                     AND arquivo_midia IS NOT NULL
                     AND midia_purgada_em IS NULL
                     AND COALESCE(analise_midia, '') = ''
                     AND tipo IN ('audio', 'imagem', 'video')
                     AND remetente NOT IN ('atendente', 'bot')
                     AND midia_analise_estado IS DISTINCT FROM 'falhou'"#,
            )
            .bind(ctx.tenant_id)
            .bind(mensagem_id)
            .bind(motivo)
            .bind(minutos)
            .bind(tipos)
            .execute(&mut **tx)
            .await?
            .rows_affected();
            (adiadas > 0).then(|| ("pendente".to_string(),))
        }
    };
    Ok(estado.map(|(e,)| e))
}
