//! Preferência do atendente pela sugestão de escrita (plano 46).
//!
//! É de quem digita, não da conversa: um atendente que não gosta não desliga a
//! sugestão do colega. O texto digitado nunca passa por aqui.
//!
//! Consultas em tempo de execução, para o cache `.sqlx` não mudar.

use sqlx::{Postgres, Transaction};

use super::atendimentos::{AtendimentoRepository, PostgresAtendimentoRepository};
use crate::errors::DbError;
use crate::security::RequestContext;
use crate::tenants::sugestao_escrita::ModoSugestao;

const ESCOPOS: &[&str] = &["atendimentos:write", "tenant:admin"];

/// O que o atendente escolheu. `None` = não escolheu nesse nível.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Preferencias {
    pub conversa: Option<bool>,
    /// "Em todas as minhas conversas".
    pub geral: Option<bool>,
}

/// O resultado da cascata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Efetiva {
    /// `false` = bloqueada pela empresa.
    pub disponivel: bool,
    pub ligada: bool,
    /// `conversa`, `usuario` ou `empresa`.
    pub origem: &'static str,
}

/// Esta conversa > todas as minhas > padrão da empresa. O bloqueio da empresa
/// vence todas.
pub fn resolver(modo: ModoSugestao, preferencias: Preferencias) -> Efetiva {
    if modo == ModoSugestao::Bloqueada {
        return Efetiva {
            disponivel: false,
            ligada: false,
            origem: "empresa",
        };
    }
    let (ligada, origem) = match (preferencias.conversa, preferencias.geral) {
        (Some(l), _) => (l, "conversa"),
        (None, Some(l)) => (l, "usuario"),
        (None, None) => (modo == ModoSugestao::Ligada, "empresa"),
    };
    Efetiva {
        disponivel: true,
        ligada,
        origem,
    }
}

async fn exigir_conversa(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
) -> Result<(), DbError> {
    let atendimento = PostgresAtendimentoRepository
        .buscar_por_id(tx, ctx, atendimento_id)
        .await?
        .ok_or(DbError::NotFound)?;
    match atendimento.fluxo_atendimento_id {
        Some(fluxo_id) => ctx.exigir_fluxo(fluxo_id),
        None => Ok(()),
    }
}

/// As preferências de quem pede, depois de conferir o acesso à conversa.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
pub async fn preferencias(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
) -> Result<Preferencias, DbError> {
    ctx.exigir_qualquer(ESCOPOS)?;
    exigir_conversa(tx, ctx, atendimento_id).await?;
    let linhas: Vec<(Option<i32>, bool)> = sqlx::query_as(
        "SELECT atendimento_id, ligada FROM oraculo_sugestao_escrita_pref \
         WHERE tenant_id = $1 AND user_id = $2 \
           AND (atendimento_id IS NULL OR atendimento_id = $3)",
    )
    .bind(ctx.tenant_id)
    .bind(ctx.user_id)
    .bind(atendimento_id)
    .fetch_all(&mut **tx)
    .await?;
    let de = |conversa: bool| {
        linhas
            .iter()
            .find(|(id, _)| id.is_some() == conversa)
            .map(|(_, ligada)| *ligada)
    };
    Ok(Preferencias {
        conversa: de(true),
        geral: de(false),
    })
}

/// Grava a escolha. `None` = todas as conversas de quem pede, e nesse caso as
/// exceções por conversa somem: quem pede "todas" espera todas.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, ligada = ligada))]
pub async fn definir(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: Option<i32>,
    ligada: bool,
) -> Result<(), DbError> {
    ctx.exigir_qualquer(ESCOPOS)?;
    let Some(atendimento_id) = atendimento_id else {
        sqlx::query(
            "DELETE FROM oraculo_sugestao_escrita_pref \
             WHERE tenant_id = $1 AND user_id = $2 AND atendimento_id IS NOT NULL",
        )
        .bind(ctx.tenant_id)
        .bind(ctx.user_id)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO oraculo_sugestao_escrita_pref (tenant_id, user_id, ligada) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (tenant_id, user_id) WHERE atendimento_id IS NULL \
             DO UPDATE SET ligada = EXCLUDED.ligada, atualizado_em = NOW()",
        )
        .bind(ctx.tenant_id)
        .bind(ctx.user_id)
        .bind(ligada)
        .execute(&mut **tx)
        .await?;
        return Ok(());
    };
    exigir_conversa(tx, ctx, atendimento_id).await?;
    sqlx::query(
        "INSERT INTO oraculo_sugestao_escrita_pref (tenant_id, user_id, atendimento_id, ligada) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (tenant_id, user_id, atendimento_id) WHERE atendimento_id IS NOT NULL \
         DO UPDATE SET ligada = EXCLUDED.ligada, atualizado_em = NOW()",
    )
    .bind(ctx.tenant_id)
    .bind(ctx.user_id)
    .bind(atendimento_id)
    .bind(ligada)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn cascata_em_todas_as_combinacoes() {
        use ModoSugestao::*;
        let opcoes = [None, Some(true), Some(false)];
        for modo in [Bloqueada, Desligada, Ligada] {
            for conversa in opcoes {
                for geral in opcoes {
                    let e = resolver(modo, Preferencias { conversa, geral });
                    let caso = format!("{modo:?} {conversa:?} {geral:?}");
                    assert_eq!(e.disponivel, modo != Bloqueada, "{caso}");
                    let esperada = match modo {
                        Bloqueada => false,
                        _ => conversa.or(geral).unwrap_or(modo == Ligada),
                    };
                    assert_eq!(e.ligada, esperada, "{caso}");
                    let origem = match (modo, conversa, geral) {
                        (Bloqueada, _, _) | (_, None, None) => "empresa",
                        (_, Some(_), _) => "conversa",
                        _ => "usuario",
                    };
                    assert_eq!(e.origem, origem, "{caso}");
                }
            }
        }
    }
}
