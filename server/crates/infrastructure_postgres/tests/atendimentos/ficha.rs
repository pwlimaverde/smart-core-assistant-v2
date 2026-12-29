//! O que a ficha do atendimento mostra, no banco real: linha do tempo, análise
//! da IA, assunto, campos extraídos, cadastro enriquecido, e o departamento da
//! conexão que recebe a conversa.

use std::sync::Arc;

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::{
        analise::analise_do_atendimento,
        atendimentos::{
            definir_assunto_se_vazio, listar_timeline, AtendimentoRepository,
            PostgresAtendimentoRepository,
        },
        campos::{
            CampoPersonalizadoRepository, PostgresCampoPersonalizadoRepository,
            PostgresValorCampoRepository, ValorCampoRepository,
        },
        etiquetas::{
            EtiquetaRepository, NotaRepository, PostgresEtiquetaRepository, PostgresNotaRepository,
        },
        mensagens::{
            anexar_analise_mensagem, MensagemRepository, NovaMensagem, PostgresMensagemRepository,
        },
        movimentos::{MovimentoFluxoRepository, PostgresMovimentoFluxoRepository},
    },
    clientes::contatos::{
        enriquecer_contato_do_atendimento, entidades_do_contato, ContatoRepository,
        PostgresContatoRepository, ValoresDoContato,
    },
    crypto::CipherManager,
    integracoes::{
        conexoes::{definir_departamento, departamento_da_conexao, departamentos_das_conexoes},
        whatsapp::{PostgresWhatsappInstanceRepository, WhatsappInstanceRepository},
    },
    operacional::{
        departamentos::{DepartamentoRepository, PostgresDepartamentoRepository},
        fluxos::{
            EtapaFluxoRepository, FluxoAtendimentoRepository, PostgresEtapaFluxoRepository,
            PostgresFluxoAtendimentoRepository,
        },
    },
    transferencia::{registrar_decisao, DecisaoIa},
    RequestContext,
};
use serde_json::json;
use sqlx::{Postgres, Transaction};

struct Ficha {
    ctx: RequestContext,
    contato: i32,
    atendimento: i32,
    etapas: Vec<i32>,
}

async fn montar(tx: &mut Transaction<'_, Postgres>, nome: Option<&str>) -> Ficha {
    let tenant = criar_tenant_para_teste(tx, "Tenant Ficha").await;
    configurar_tenant_transacao(tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let departamento = PostgresDepartamentoRepository
        .criar(tx, &ctx, "Vendas", None)
        .await
        .unwrap();
    let fluxo = PostgresFluxoAtendimentoRepository
        .criar(tx, &ctx, departamento.id, "Vendas", None)
        .await
        .unwrap();
    let mut etapas = Vec::new();
    for (ordem, (nome, tipo)) in [("Entrada", "fila"), ("Produção", "trabalho")]
        .into_iter()
        .enumerate()
    {
        etapas.push(
            PostgresEtapaFluxoRepository
                .criar(tx, &ctx, fluxo.id, nome, ordem as i32 + 1, tipo, None)
                .await
                .unwrap()
                .id,
        );
    }
    let contato = PostgresContatoRepository
        .salvar(tx, &ctx, "5511950003003", nome)
        .await
        .unwrap()
        .id;
    let atendimento = PostgresAtendimentoRepository
        .criar(
            tx,
            &ctx,
            contato,
            Some(departamento.id),
            Some(fluxo.id),
            Some(etapas[0]),
        )
        .await
        .unwrap()
        .id;
    Ficha {
        ctx,
        contato,
        atendimento,
        etapas,
    }
}

async fn mensagem(tx: &mut Transaction<'_, Postgres>, f: &Ficha, texto: &str) -> i32 {
    PostgresMensagemRepository
        .criar(
            tx,
            &f.ctx,
            NovaMensagem::nova(f.atendimento, "texto", texto, "5511950003003"),
        )
        .await
        .unwrap()
        .id
}

#[tokio::test]
async fn linha_do_tempo_junta_abertura_movimento_nota_etiqueta_e_fim_em_ordem() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let f = montar(&mut tx, Some("Joana")).await;

    PostgresMovimentoFluxoRepository
        .criar(
            &mut tx,
            &f.ctx,
            f.atendimento,
            Some(f.etapas[0]),
            f.etapas[1],
            None,
            Some("aprovado"),
            false,
        )
        .await
        .unwrap();
    for texto in ["Ligar amanhã", "nota apagada"] {
        PostgresNotaRepository
            .criar(&mut tx, &f.ctx, f.atendimento, texto, None)
            .await
            .unwrap();
    }
    let etiqueta = PostgresEtiquetaRepository
        .criar(&mut tx, &f.ctx, "VIP", None)
        .await
        .unwrap();
    PostgresEtiquetaRepository
        .aplicar(&mut tx, &f.ctx, f.atendimento, etiqueta.id)
        .await
        .unwrap();
    PostgresAtendimentoRepository
        .atualizar_status(&mut tx, &f.ctx, f.atendimento, "resolvido")
        .await
        .unwrap();
    // Dentro de uma transação `NOW()` não anda: os horários são postos à mão
    // para a ordem ter o que provar.
    for sql in [
        "UPDATE oraculo_atendimento SET data_inicio = NOW() - INTERVAL '5 hours', data_fim = NOW() \
         WHERE id = $1",
        "UPDATE oraculo_movimento_fluxo SET data_movimento = NOW() - INTERVAL '3 hours' \
         WHERE atendimento_id = $1",
        "UPDATE atu_nota SET criado_em = NOW() - INTERVAL '4 hours' WHERE atendimento_id = $1",
        "UPDATE atu_nota SET excluido_em = NOW() \
         WHERE atendimento_id = $1 AND texto = 'nota apagada'",
        "UPDATE atu_etiqueta_atendimento SET aplicada_em = NOW() - INTERVAL '2 hours' \
         WHERE atendimento_id = $1",
    ] {
        sqlx::query(sql)
            .bind(f.atendimento)
            .execute(&mut *tx)
            .await
            .unwrap();
    }

    let eventos = listar_timeline(&mut tx, &f.ctx, f.atendimento)
        .await
        .unwrap();
    let resumo: Vec<(&str, &str, bool)> = eventos
        .iter()
        .map(|e| (e.tipo.as_str(), e.descricao.as_str(), e.automatico))
        .collect();
    assert_eq!(
        resumo,
        vec![
            ("aberto", "Conversa iniciada", true),
            ("nota", "Ligar amanhã", false),
            ("movido", "Entrada → Produção (aprovado)", false),
            ("etiqueta", "VIP", false),
            ("encerrado", "Atendimento resolvido", false),
        ]
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn analise_soma_as_mensagens_e_ignora_a_decisao_da_sombra() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let f = montar(&mut tx, Some("Joana")).await;

    // Conversa nova: tudo vazio, sem erro.
    let vazia = analise_do_atendimento(&mut tx, &f.ctx, f.atendimento)
        .await
        .unwrap();
    assert!(vazia.intencoes.is_empty() && vazia.entidades.is_empty());
    assert!(vazia.ultima_decisao.is_none());
    assert_eq!(
        (vazia.sentimento_label.as_str(), vazia.sentimento_nota),
        ("", 0)
    );

    let primeira = mensagem(&mut tx, &f, "quero 100 cartões").await;
    let segunda = mensagem(&mut tx, &f, "na verdade 200").await;
    let estranha = mensagem(&mut tx, &f, "formato inesperado").await;
    for (id, intencoes, entidades) in [
        (
            primeira,
            json!([{"tipo": "orcamento", "confianca": 0.9}]),
            json!([{"tipo": "quantidade", "valor": "100", "confianca": 0.9}]),
        ),
        (
            segunda,
            json!([{"tipo": "orcamento", "confianca": 0.6}, {"tipo": "", "confianca": 1}]),
            json!([
                {"tipo": "quantidade", "valor": "200", "confianca": 0.7},
                {"tipo": "cor", "valor": "", "confianca": 0.7}
            ]),
        ),
        // Objeto no lugar da lista não pode derrubar a ficha.
        (estranha, json!({"tipo": "x"}), json!({})),
    ] {
        anexar_analise_mensagem(&mut tx, &f.ctx, id, &intencoes, &entidades)
            .await
            .unwrap();
    }
    PostgresAtendimentoRepository
        .atualizar_sentimento(&mut tx, &f.ctx, f.atendimento, 4, "positivo")
        .await
        .unwrap();
    for (vale, motivo) in [(true, "regra Orçamento"), (false, "só na sombra")] {
        registrar_decisao(
            &mut tx,
            f.ctx.tenant_id,
            &DecisaoIa {
                atendimento_id: Some(f.atendimento),
                etapa: "resposta".into(),
                motor: "jev".into(),
                ato: "transferir".into(),
                transferiu: true,
                vale,
                motivo: motivo.into(),
                sinais: json!({}),
                trechos_aprovados: json!([]),
                trechos_descartados: json!([]),
                problemas: json!([]),
                etapas: json!({}),
                campos_perguntados: json!([]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    let a = analise_do_atendimento(&mut tx, &f.ctx, f.atendimento)
        .await
        .unwrap();
    assert_eq!(a.intencoes.len(), 1);
    assert_eq!(a.intencoes[0].tipo, "orcamento");
    assert_eq!((a.intencoes[0].confianca, a.intencoes[0].vezes), (0.9, 2));
    assert_eq!(a.entidades.len(), 1);
    assert_eq!(a.entidades[0].valor, "200", "a correção do cliente vale");
    assert_eq!(
        (a.sentimento_label.as_str(), a.sentimento_nota),
        ("positivo", 4)
    );
    assert_eq!(a.ultima_decisao.unwrap().motivo, "regra Orçamento");

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn assunto_da_ia_so_entra_quando_esta_vazio() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let f = montar(&mut tx, Some("Joana")).await;
    sqlx::query("UPDATE oraculo_atendimento SET assunto = '   ' WHERE id = $1")
        .bind(f.atendimento)
        .execute(&mut *tx)
        .await
        .unwrap();

    assert!(
        definir_assunto_se_vazio(&mut tx, &f.ctx, f.atendimento, "Orçamento")
            .await
            .unwrap(),
        "só espaços é vazio"
    );
    assert!(
        !definir_assunto_se_vazio(&mut tx, &f.ctx, f.atendimento, "Outro")
            .await
            .unwrap()
    );
    let gravado = PostgresAtendimentoRepository
        .buscar_por_id(&mut tx, &f.ctx, f.atendimento)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(gravado.assunto.as_deref(), Some("Orçamento"));

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn valor_da_ia_nao_passa_por_cima_de_gente_nem_repreenche_o_apagado() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let f = montar(&mut tx, Some("Joana")).await;
    let valores = PostgresValorCampoRepository;
    let mut campos = Vec::new();
    for slug in ["livre", "de-gente", "apagado", "apagado-pela-ia"] {
        campos.push(
            PostgresCampoPersonalizadoRepository
                .criar(&mut tx, &f.ctx, slug, slug, "GLOBAL", "texto", None)
                .await
                .unwrap()
                .id,
        );
    }
    for (campo, valor, origem) in [
        (campos[1], json!("da pessoa"), "MANUAL"),
        (campos[2], json!(null), "MANUAL"),
        (campos[3], json!(null), "IA"),
    ] {
        valores
            .upsert(&mut tx, &f.ctx, f.atendimento, campo, valor, origem, None)
            .await
            .unwrap();
    }

    let mut gravou = Vec::new();
    for (campo, valor, confianca) in [
        (campos[0], "firme", 0.9),
        (campos[0], "palpite", 0.6),
        (campos[0], "corrigido", 0.9),
        (campos[1], "da ia", 1.0),
        (campos[2], "da ia", 1.0),
        (campos[3], "da ia", 1.0),
    ] {
        gravou.push(
            valores
                .upsert_da_ia(
                    &mut tx,
                    &f.ctx,
                    f.atendimento,
                    campo,
                    json!(valor),
                    confianca,
                    None,
                )
                .await
                .unwrap(),
        );
    }
    assert_eq!(gravou, [true, false, true, false, false, false]);

    let finais = valores
        .listar_por_atendimento(&mut tx, &f.ctx, f.atendimento)
        .await
        .unwrap();
    let de = |campo: i64| finais.iter().find(|v| v.campo_id == campo).unwrap();
    assert_eq!(de(campos[0]).valor, json!("corrigido"));
    assert_eq!(de(campos[1]).valor, json!("da pessoa"));
    assert_eq!(de(campos[1]).origem, "MANUAL");
    assert_eq!(de(campos[2]).valor, json!(null));
    assert_eq!(de(campos[3]).valor, json!(null));

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn enriquecimento_so_preenche_o_que_falta_no_cadastro() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let f = montar(&mut tx, Some("Joana Cadastrada")).await;
    let valores = |cidade: &str, extra: (&str, &str)| ValoresDoContato {
        nome: Some("Nome da Conversa".into()),
        email: Some("joana@exemplo.com".into()),
        extras: json!({ "cidade": cidade, extra.0: extra.1 })
            .as_object()
            .unwrap()
            .clone(),
    };

    let (contato, preenchidos) = enriquecer_contato_do_atendimento(
        &mut tx,
        &f.ctx,
        f.atendimento,
        &valores("Fortaleza", ("ramo", "gráfica")),
    )
    .await
    .unwrap();
    assert_eq!(contato, f.contato);
    assert_eq!(preenchidos, ["email", "metadados.entidades"]);

    // De novo com outros valores: o que já estava ganha, o que falta entra.
    enriquecer_contato_do_atendimento(
        &mut tx,
        &f.ctx,
        f.atendimento,
        &valores("Recife", ("porte", "pequeno")),
    )
    .await
    .unwrap();
    let cadastro = PostgresContatoRepository
        .buscar_por_id(&mut tx, &f.ctx, f.contato)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cadastro.nome_contato.as_deref(), Some("Joana Cadastrada"));
    assert_eq!(cadastro.email.as_deref(), Some("joana@exemplo.com"));
    assert_eq!(
        entidades_do_contato(&mut tx, &f.ctx, f.atendimento)
            .await
            .unwrap(),
        json!({"cidade": "Fortaleza", "ramo": "gráfica", "porte": "pequeno"})
    );

    let (ninguem, nada) = enriquecer_contato_do_atendimento(
        &mut tx,
        &f.ctx,
        i32::MAX,
        &valores("Recife", ("porte", "pequeno")),
    )
    .await
    .unwrap();
    assert_eq!((ninguem, nada.len()), (0, 0));

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn cada_conexao_guarda_o_proprio_departamento_e_so_do_tenant() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let cipher = Arc::new(CipherManager::new_from_env().unwrap());

    let vizinho = criar_tenant_para_teste(&mut tx, "Tenant Vizinho").await;
    configurar_tenant_transacao(&mut tx, vizinho.id).await;
    let alheio = PostgresDepartamentoRepository
        .criar(&mut tx, &criar_contexto_teste(vizinho.id), "Alheio", None)
        .await
        .unwrap()
        .id;

    let f = montar(&mut tx, None).await;
    let mut conexoes = Vec::new();
    let mut departamentos = Vec::new();
    for nome in ["comercial", "assistencia"] {
        conexoes.push(
            PostgresWhatsappInstanceRepository
                .criar(&mut tx, &f.ctx, &cipher, nome, "k", "evolution")
                .await
                .unwrap()
                .id,
        );
        departamentos.push(
            PostgresDepartamentoRepository
                .criar(&mut tx, &f.ctx, nome, None)
                .await
                .unwrap()
                .id,
        );
    }
    for (conexao, departamento) in conexoes.iter().zip(&departamentos) {
        assert!(
            definir_departamento(&mut tx, &f.ctx, *conexao, Some(*departamento))
                .await
                .unwrap()
        );
    }
    for (conexao, departamento) in conexoes.iter().zip(&departamentos) {
        assert_eq!(
            departamento_da_conexao(&mut tx, &f.ctx, *conexao)
                .await
                .unwrap(),
            Some(*departamento)
        );
    }

    // Departamento de outro tenant nunca vira o destino.
    definir_departamento(&mut tx, &f.ctx, conexoes[0], Some(alheio))
        .await
        .unwrap();
    assert_eq!(
        departamento_da_conexao(&mut tx, &f.ctx, conexoes[0])
            .await
            .unwrap(),
        None
    );
    let lista = departamentos_das_conexoes(&mut tx, &f.ctx).await.unwrap();
    let nome_de = |id: i32| {
        lista
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .departamento_nome
            .clone()
    };
    assert_eq!(nome_de(conexoes[0]), None);
    assert_eq!(nome_de(conexoes[1]).as_deref(), Some("assistencia"));
    assert_eq!(
        departamento_da_conexao(&mut tx, &f.ctx, i32::MAX)
            .await
            .unwrap(),
        None
    );

    tx.rollback().await.unwrap();
}
