//! A lista do quadro no banco real: busca, filtros, prioridade, atribuição e o
//! recorte por fluxo.

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::{
        atendimentos::{
            atendente_do_usuario, definir_prioridade, exportar_quadro, listar_ativos_do_tenant,
            listar_do_quadro, AtendimentoRepository, FiltroDoQuadro, PostgresAtendimentoRepository,
        },
        etiquetas::{EtiquetaRepository, PostgresEtiquetaRepository},
        mensagens::{MensagemRepository, NovaMensagem, PostgresMensagemRepository},
    },
    clientes::{
        clientes::{criar_cliente, vincular_contato, DadosCliente},
        contatos::{ContatoRepository, PostgresContatoRepository},
    },
    operacional::{
        atendentes::{AtendenteRepository, PostgresAtendenteRepository},
        departamentos::{DepartamentoRepository, PostgresDepartamentoRepository},
        fluxos::{FluxoAtendimentoRepository, PostgresFluxoAtendimentoRepository},
    },
    RequestContext,
};
use sqlx::{Postgres, Transaction};

/// Duas conversas bem diferentes: a "alvo", que cada filtro tem de achar
/// sozinha, e a "outra", que nenhum deles pode trazer junto.
struct Quadro {
    ctx: RequestContext,
    departamento: i32,
    fluxo_alvo: i32,
    atendente: i32,
    etiqueta: i64,
    alvo: i32,
    outra: i32,
}

async fn conversa(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
    nome: &str,
    departamento: i32,
    fluxo: i32,
) -> (i32, i32) {
    let contato = PostgresContatoRepository
        .salvar(tx, ctx, telefone, Some(nome))
        .await
        .unwrap()
        .id;
    let id = PostgresAtendimentoRepository
        .criar(tx, ctx, contato, Some(departamento), Some(fluxo), None)
        .await
        .unwrap()
        .id;
    (contato, id)
}

async fn montar(tx: &mut Transaction<'_, Postgres>) -> Quadro {
    let tenant = criar_tenant_para_teste(tx, "Tenant Quadro").await;
    configurar_tenant_transacao(tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let mut departamentos = Vec::new();
    let mut fluxos = Vec::new();
    for nome in ["Vendas", "Suporte"] {
        let d = PostgresDepartamentoRepository
            .criar(tx, &ctx, nome, None)
            .await
            .unwrap();
        let f = PostgresFluxoAtendimentoRepository
            .criar(tx, &ctx, d.id, nome, None)
            .await
            .unwrap();
        departamentos.push(d.id);
        fluxos.push(f.id);
    }

    let (contato, alvo) = conversa(
        tx,
        &ctx,
        "5511950001001",
        "Joana Alvo",
        departamentos[0],
        fluxos[0],
    )
    .await;
    let (_, outra) = conversa(
        tx,
        &ctx,
        "5521960002002",
        "Pedro Outro",
        departamentos[1],
        fluxos[1],
    )
    .await;

    sqlx::query("UPDATE oraculo_atendimento SET assunto = 'Banner 3x2' WHERE id = $1")
        .bind(alvo)
        .execute(&mut **tx)
        .await
        .unwrap();
    sqlx::query("UPDATE oraculo_contato SET nome_perfil_whatsapp = 'Jo Perfil' WHERE id = $1")
        .bind(contato)
        .execute(&mut **tx)
        .await
        .unwrap();
    let empresa = criar_cliente(
        tx,
        &ctx,
        &DadosCliente {
            nome_fantasia: "Gráfica São João".into(),
            tipo: Some("pj".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(vincular_contato(tx, &ctx, empresa, contato, true)
        .await
        .unwrap());

    let atendente = PostgresAtendenteRepository
        .criar(
            tx,
            &ctx,
            "Dona da conversa",
            "dona@exemplo.com",
            "Vendas",
            fluxos[0],
            None,
        )
        .await
        .unwrap()
        .id;
    sqlx::query("UPDATE oraculo_atendente SET usuario_id = $2 WHERE id = $1")
        .bind(atendente)
        .bind(ctx.user_id)
        .execute(&mut **tx)
        .await
        .unwrap();
    assert!(PostgresAtendimentoRepository
        .atribuir_se_livre(tx, &ctx, alvo, atendente)
        .await
        .unwrap());
    assert!(definir_prioridade(tx, &ctx, alvo, "urgente").await.unwrap());

    let etiqueta = PostgresEtiquetaRepository
        .criar(tx, &ctx, "Orçamento", None)
        .await
        .unwrap()
        .id;
    PostgresEtiquetaRepository
        .aplicar(tx, &ctx, alvo, etiqueta)
        .await
        .unwrap();
    PostgresMensagemRepository
        .criar(
            tx,
            &ctx,
            NovaMensagem::nova(alvo, "texto", "quanto custa?", "5511950001001"),
        )
        .await
        .unwrap();

    Quadro {
        ctx,
        departamento: departamentos[0],
        fluxo_alvo: fluxos[0],
        atendente,
        etiqueta,
        alvo,
        outra,
    }
}

async fn ids(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    status: &str,
    filtro: &FiltroDoQuadro,
) -> Vec<i32> {
    let mut ids: Vec<i32> = listar_do_quadro(tx, ctx, status, None, filtro, 50)
        .await
        .unwrap()
        .iter()
        .map(|a| a.id)
        .collect();
    ids.sort_unstable();
    ids
}

fn busca(texto: &str) -> FiltroDoQuadro {
    FiltroDoQuadro {
        busca: texto.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn cada_filtro_acha_so_a_conversa_certa_com_e_sem_status() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let q = montar(&mut tx).await;

    let filtros = [
        ("nome do contato, outra caixa", busca("  joana ")),
        ("nome do perfil", busca("jo perfil")),
        ("pedaço do telefone", busca("950001001")),
        ("assunto", busca("banner")),
        ("empresa sem acento", busca("grafica sao")),
        (
            "atendente",
            FiltroDoQuadro {
                atendente_id: Some(q.atendente),
                ..Default::default()
            },
        ),
        (
            "minhas",
            FiltroDoQuadro {
                somente_meus: true,
                ..Default::default()
            },
        ),
        (
            "prioridade",
            FiltroDoQuadro {
                prioridade: "urgente".into(),
                ..Default::default()
            },
        ),
        (
            "etiqueta",
            FiltroDoQuadro {
                etiqueta_id: Some(q.etiqueta),
                ..Default::default()
            },
        ),
        (
            "não lidas",
            FiltroDoQuadro {
                somente_nao_lidos: true,
                ..Default::default()
            },
        ),
    ];
    // Com o status informado os filtros eram descartados, e vinha a fila toda.
    for status in ["", "fila"] {
        for (caso, filtro) in &filtros {
            assert_eq!(
                ids(&mut tx, &q.ctx, status, filtro).await,
                vec![q.alvo],
                "{caso}, status '{status}'"
            );
        }
    }

    let sem_dono = FiltroDoQuadro {
        atendente_id: Some(-1),
        ..Default::default()
    };
    assert_eq!(ids(&mut tx, &q.ctx, "", &sem_dono).await, vec![q.outra]);
    assert!(ids(&mut tx, &q.ctx, "", &busca("não existe"))
        .await
        .is_empty());
    // `%` e `_` são texto da busca, não curinga.
    assert!(ids(&mut tx, &q.ctx, "", &busca("%")).await.is_empty());

    let do_departamento = listar_ativos_do_tenant(
        &mut tx,
        &q.ctx,
        Some(q.departamento),
        &FiltroDoQuadro::default(),
        50,
    )
    .await
    .unwrap();
    assert_eq!(do_departamento.len(), 1);
    assert_eq!(do_departamento[0].id, q.alvo);

    // A exportação usa outra consulta: a busca precisa valer nela também.
    let exportado = exportar_quadro(&mut tx, &q.ctx, None, &busca("grafica sao"), 50)
        .await
        .unwrap();
    assert_eq!(exportado.len(), 1);
    assert_eq!(exportado[0].id, q.alvo);
    assert_eq!(exportado[0].prioridade, "urgente");
    assert_eq!(exportado[0].atendente.as_deref(), Some("Dona da conversa"));

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn lista_de_status_e_arquivado_so_quando_pedido() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let q = montar(&mut tx).await;
    let repo = PostgresAtendimentoRepository;
    repo.atualizar_status(&mut tx, &q.ctx, q.alvo, "pendencia")
        .await
        .unwrap();
    repo.atualizar_status(&mut tx, &q.ctx, q.outra, "arquivado")
        .await
        .unwrap();

    let tudo = FiltroDoQuadro::default();
    assert_eq!(ids(&mut tx, &q.ctx, "", &tudo).await, vec![q.alvo]);
    assert_eq!(
        ids(&mut tx, &q.ctx, "fila, pendencia", &tudo).await,
        vec![q.alvo]
    );
    assert_eq!(
        ids(&mut tx, &q.ctx, "arquivado", &tudo).await,
        vec![q.outra]
    );
    assert!(ids(&mut tx, &q.ctx, "fila", &tudo).await.is_empty());

    tx.rollback().await.unwrap();
}

/// O recorte por fluxo vem antes do limite: a conversa mais recente é de um
/// fluxo que a pessoa não vê, e ela não pode ocupar a única vaga da página.
#[tokio::test]
async fn limite_conta_so_o_que_a_pessoa_pode_ver() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let q = montar(&mut tx).await;
    sqlx::query(
        "UPDATE oraculo_atendimento SET data_ultima_mensagem = NOW() + INTERVAL '1 hour' \
         WHERE id = $1",
    )
    .bind(q.outra)
    .execute(&mut *tx)
    .await
    .unwrap();
    let mut atendente = q.ctx.clone();
    atendente.user_scopes = vec!["atendimentos:read".into()];
    atendente.flow_permissions = vec![q.fluxo_alvo];

    for status in ["", "fila"] {
        let vistos = listar_do_quadro(
            &mut tx,
            &atendente,
            status,
            None,
            &FiltroDoQuadro::default(),
            1,
        )
        .await
        .unwrap();
        assert_eq!(
            vistos.iter().map(|a| a.id).collect::<Vec<_>>(),
            vec![q.alvo],
            "status '{status}'"
        );
    }

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn prioridade_e_atribuicao_exigem_escrita_e_atendimento_do_tenant() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let q = montar(&mut tx).await;
    let repo = PostgresAtendimentoRepository;

    assert!(!definir_prioridade(&mut tx, &q.ctx, i32::MAX, "alta")
        .await
        .unwrap());
    let mut leitor = q.ctx.clone();
    leitor.user_scopes = vec!["atendimentos:read".into()];
    assert!(definir_prioridade(&mut tx, &leitor, q.alvo, "baixa")
        .await
        .is_err());
    assert!(repo
        .atribuir_se_livre(&mut tx, &leitor, q.outra, q.atendente)
        .await
        .is_err());

    // "Atribuir a mim" traduz o usuário da sessão em atendente.
    assert_eq!(
        atendente_do_usuario(&mut tx, &q.ctx).await.unwrap(),
        Some(q.atendente)
    );
    let mut ninguem = q.ctx.clone();
    ninguem.user_id = i32::MAX;
    assert_eq!(atendente_do_usuario(&mut tx, &ninguem).await.unwrap(), None);

    repo.desatribuir(&mut tx, &q.ctx, q.alvo).await.unwrap();
    let solta = repo
        .buscar_por_id(&mut tx, &q.ctx, q.alvo)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(solta.atendente_humano_id, None);
    assert_eq!(solta.prioridade, "urgente", "a leitora não pôde mudar");

    // Quem saiu da equipe não recebe conversa pelo atalho.
    assert!(PostgresAtendenteRepository
        .desativar(&mut tx, &q.ctx, q.atendente)
        .await
        .unwrap());
    assert_eq!(atendente_do_usuario(&mut tx, &q.ctx).await.unwrap(), None);

    tx.rollback().await.unwrap();
}
