//! Quem lê o histórico de uma conversa: quem enxerga o fluxo, o responsável e
//! os administradores (e o worker, pelo escopo `*`). Vale para a primeira
//! carga, para a rolagem e para a linha do tempo.

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::{
        atendimentos::{listar_timeline, AtendimentoRepository, PostgresAtendimentoRepository},
        mensagens::{
            listar_anteriores_a, MensagemRepository, NovaMensagem, PostgresMensagemRepository,
        },
    },
    clientes::contatos::{ContatoRepository, PostgresContatoRepository},
    operacional::{
        atendentes::{AtendenteRepository, PostgresAtendenteRepository},
        departamentos::{DepartamentoRepository, PostgresDepartamentoRepository},
        fluxos::{FluxoAtendimentoRepository, PostgresFluxoAtendimentoRepository},
    },
    DbError, RequestContext,
};
use sqlx::{Postgres, Transaction};

/// Lê pelos três caminhos; todos têm de dar a mesma resposta. Devolve quantas
/// mensagens a primeira carga trouxe.
async fn ler(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
) -> Result<usize, DbError> {
    let primeira = PostgresMensagemRepository
        .listar_por_atendimento(tx, ctx, atendimento_id, 50, 0)
        .await;
    let rolagem = listar_anteriores_a(tx, ctx, atendimento_id, i32::MAX, 50).await;
    let linha_do_tempo = listar_timeline(tx, ctx, atendimento_id).await;
    assert_eq!(primeira.is_ok(), rolagem.is_ok(), "a rolagem divergiu");
    assert_eq!(
        primeira.is_ok(),
        linha_do_tempo.is_ok(),
        "a linha do tempo divergiu"
    );
    primeira.map(|m| m.len())
}

#[tokio::test]
async fn so_le_o_historico_quem_acessa_o_fluxo_o_responsavel_e_o_administrador() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Acesso Histórico").await;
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
    let contato = PostgresContatoRepository
        .salvar(&mut tx, &admin, "5511950000219", Some("Contato"))
        .await
        .unwrap();
    let com_fluxo = PostgresAtendimentoRepository
        .criar(&mut tx, &admin, contato.id, None, Some(fluxo.id), None)
        .await
        .unwrap()
        .id;
    let sem_fluxo = PostgresAtendimentoRepository
        .criar(&mut tx, &admin, contato.id, None, None, None)
        .await
        .unwrap()
        .id;
    for id in [com_fluxo, sem_fluxo] {
        PostgresMensagemRepository
            .criar(
                &mut tx,
                &admin,
                NovaMensagem::nova(id, "texto", "olá", "5511950000219"),
            )
            .await
            .unwrap();
    }

    let pessoa = |fluxos: Vec<i32>, escopos: &[&str]| RequestContext {
        user_scopes: escopos.iter().map(|e| e.to_string()).collect(),
        flow_permissions: fluxos,
        ..admin.clone()
    };
    let leitura = &["atendimentos:read"][..];
    let do_fluxo = pessoa(vec![fluxo.id], leitura);
    let de_outro_fluxo = pessoa(vec![fluxo.id + 1], leitura);
    let sem_escopo = pessoa(vec![fluxo.id], &["clientes:read"]);
    let worker = RequestContext {
        user_id: 0,
        ..pessoa(vec![], &["*"])
    };

    for permitido in [&admin, &worker, &do_fluxo] {
        assert_eq!(ler(&mut tx, permitido, com_fluxo).await.unwrap(), 1);
        assert_eq!(ler(&mut tx, permitido, sem_fluxo).await.unwrap(), 1);
    }

    let negado = ler(&mut tx, &de_outro_fluxo, com_fluxo).await;
    assert!(matches!(negado, Err(DbError::PermissionDenied)));
    // Antes do roteamento, basta o escopo de leitura.
    assert_eq!(ler(&mut tx, &de_outro_fluxo, sem_fluxo).await.unwrap(), 1);
    for id in [com_fluxo, sem_fluxo] {
        let negado = ler(&mut tx, &sem_escopo, id).await;
        assert!(matches!(negado, Err(DbError::PermissionDenied)));
    }
    let inexistente = ler(&mut tx, &do_fluxo, i32::MAX).await;
    assert!(matches!(inexistente, Err(DbError::NotFound)));

    // O responsável lê a conversa mesmo sem o fluxo; outro atendente, não.
    let mut atendentes = Vec::new();
    for nome in ["Responsável", "Outra pessoa"] {
        let atendente = PostgresAtendenteRepository
            .criar(
                &mut tx,
                &admin,
                nome,
                &format!("a{}@acesso.exemplo", atendentes.len()),
                "Vendas",
                fluxo.id,
                Some(departamento.id),
            )
            .await
            .unwrap();
        atendentes.push(atendente.id);
    }
    sqlx::query("UPDATE oraculo_atendente SET usuario_id = $1 WHERE tenant_id = $2 AND id = $3")
        .bind(de_outro_fluxo.user_id)
        .bind(tenant.id)
        .bind(atendentes[0])
        .execute(&mut *tx)
        .await
        .unwrap();
    for (responsavel, le) in [(atendentes[0], true), (atendentes[1], false)] {
        sqlx::query(
            "UPDATE oraculo_atendimento SET atendente_humano_id = $1 \
             WHERE tenant_id = $2 AND id = $3",
        )
        .bind(responsavel)
        .bind(tenant.id)
        .bind(com_fluxo)
        .execute(&mut *tx)
        .await
        .unwrap();
        let resultado = ler(&mut tx, &de_outro_fluxo, com_fluxo).await;
        assert_eq!(resultado.is_ok(), le);
    }
    tx.rollback().await.unwrap();
}
