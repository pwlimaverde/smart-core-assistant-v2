//! Preferência da sugestão de escrita (plano 46) contra o banco: alcance de
//! cada escolha e acesso ao fluxo.

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::{
        atendimentos::{AtendimentoRepository, PostgresAtendimentoRepository},
        sugestao_escrita::{definir, preferencias, Preferencias},
    },
    clientes::contatos::{ContatoRepository, PostgresContatoRepository},
    operacional::{
        departamentos::{DepartamentoRepository, PostgresDepartamentoRepository},
        fluxos::{FluxoAtendimentoRepository, PostgresFluxoAtendimentoRepository},
    },
    DbError, RequestContext,
};
use sqlx::{Postgres, Transaction};

async fn abrir(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
    fluxo_id: Option<i32>,
) -> i32 {
    let contato = PostgresContatoRepository
        .salvar(tx, ctx, telefone, Some("Contato"))
        .await
        .unwrap();
    PostgresAtendimentoRepository
        .criar(tx, ctx, contato.id, None, fluxo_id, None)
        .await
        .unwrap()
        .id
}

fn escolhas(conversa: Option<bool>, geral: Option<bool>) -> Preferencias {
    Preferencias { conversa, geral }
}

#[tokio::test]
async fn escolha_por_conversa_e_excecao_e_todas_apaga_as_excecoes() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Preferência").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let a = abrir(&mut tx, &ctx, "5511999990146", None).await;
    let b = abrir(&mut tx, &ctx, "5511999990147", None).await;

    let lidas = preferencias(&mut tx, &ctx, a).await.unwrap();
    assert_eq!(lidas, escolhas(None, None));

    // Gravar de novo atualiza a mesma linha, nos dois níveis.
    for ligada in [true, false] {
        definir(&mut tx, &ctx, Some(a), ligada).await.unwrap();
        definir(&mut tx, &ctx, None, !ligada).await.unwrap();
        definir(&mut tx, &ctx, Some(a), ligada).await.unwrap();
    }
    let lidas = preferencias(&mut tx, &ctx, a).await.unwrap();
    assert_eq!(lidas, escolhas(Some(false), Some(true)));
    let lidas = preferencias(&mut tx, &ctx, b).await.unwrap();
    assert_eq!(
        lidas,
        escolhas(None, Some(true)),
        "a exceção é só da conversa"
    );

    definir(&mut tx, &ctx, None, true).await.unwrap();
    let lidas = preferencias(&mut tx, &ctx, a).await.unwrap();
    assert_eq!(lidas, escolhas(None, Some(true)), "todas são todas");
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn sem_acesso_ao_fluxo_nao_le_nem_grava() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Preferência Fluxo").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let admin = criar_contexto_teste(tenant.id);
    let departamento = PostgresDepartamentoRepository
        .criar(&mut tx, &admin, "Vendas", None)
        .await
        .unwrap();
    let fluxo = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &admin, departamento.id, "Balcão", None)
        .await
        .unwrap();
    let id = abrir(&mut tx, &admin, "5511999990148", Some(fluxo.id)).await;

    let atendente = |fluxos: Vec<i32>, escopos: &[&str]| RequestContext {
        user_scopes: escopos.iter().map(|e| e.to_string()).collect(),
        flow_permissions: fluxos,
        ..admin.clone()
    };
    let com_fluxo = atendente(vec![fluxo.id], &["atendimentos:read", "atendimentos:write"]);
    assert!(preferencias(&mut tx, &com_fluxo, id).await.is_ok());

    for negado in [
        atendente(vec![], &["atendimentos:read", "atendimentos:write"]),
        atendente(vec![fluxo.id], &["atendimentos:read"]),
    ] {
        let lido = preferencias(&mut tx, &negado, id).await;
        assert!(matches!(lido, Err(DbError::PermissionDenied)));
        let gravado = definir(&mut tx, &negado, Some(id), true).await;
        assert!(matches!(gravado, Err(DbError::PermissionDenied)));
    }
    let inexistente = definir(&mut tx, &admin, Some(i32::MAX), true).await;
    assert!(matches!(inexistente, Err(DbError::NotFound)));
    tx.rollback().await.unwrap();
}
