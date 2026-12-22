//! Encaminhamento de mensagens contra o banco: destinos, cota, teto, horários,
//! idempotência e busca.

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::{
        atendimentos::{AtendimentoRepository, PostgresAtendimentoRepository},
        encaminhamento::{
            gravar, listar_destinos, preparar, Conferido, Gravacao, MidiaConferida, Pedido,
            Politica, Preparacao, Recusa, ResultadoDoDestino,
        },
        mensagens::{MensagemRepository, NovaMensagem, PostgresMensagemRepository},
    },
    clientes::contatos::{ContatoRepository, PostgresContatoRepository},
    operacional::{
        departamentos::{DepartamentoRepository, PostgresDepartamentoRepository},
        fluxos::{FluxoAtendimentoRepository, PostgresFluxoAtendimentoRepository},
    },
    run_in_tenant_transaction, DbError, RequestContext,
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

const BYTES: i64 = 2_048;

/// Atendimento, chave do objeto, lote, mensagem de origem e conteúdo.
type LinhaEncaminhada = (i32, String, Option<Uuid>, Option<i32>, String);

struct Cenario {
    ctx: RequestContext,
    /// Atendimento da mídia de origem.
    origem: i32,
    mensagem_id: i32,
}

async fn conectar(tx: &mut Transaction<'_, Postgres>, tenant_id: Uuid) {
    sqlx::query(
        "INSERT INTO whatsapp_instance (tenant_id, name, api_key, provider, connection_state) \
         VALUES ($1, $2, '{}'::jsonb, 'evolution', 'connected')",
    )
    .bind(tenant_id)
    .bind(format!("enc-{}", Uuid::new_v4()))
    .execute(&mut **tx)
    .await
    .unwrap();
}

async fn abrir_atendimento(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
    nome: &str,
    fluxo_id: Option<i32>,
) -> i32 {
    let contato = PostgresContatoRepository
        .salvar(tx, ctx, telefone, Some(nome))
        .await
        .unwrap();
    PostgresAtendimentoRepository
        .criar(tx, ctx, contato.id, None, fluxo_id, None)
        .await
        .unwrap()
        .id
}

async fn mudar_status(tx: &mut Transaction<'_, Postgres>, atendimento_id: i32, status: &str) {
    sqlx::query("UPDATE oraculo_atendimento SET status = $2 WHERE id = $1")
        .bind(atendimento_id)
        .bind(status)
        .execute(&mut **tx)
        .await
        .unwrap();
}

/// Tenant com conexão ativa e uma foto recebida de um contato.
async fn montar(tx: &mut Transaction<'_, Postgres>) -> Cenario {
    let tenant = criar_tenant_para_teste(tx, "Tenant Encaminhamento").await;
    configurar_tenant_transacao(tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    conectar(tx, tenant.id).await;
    let origem = abrir_atendimento(tx, &ctx, "5511999990000", "Origem", None).await;
    let msg = PostgresMensagemRepository
        .criar(
            tx,
            &ctx,
            NovaMensagem::nova(origem, "imagem", "", "5511999990000"),
        )
        .await
        .unwrap();
    sqlx::query(
        "UPDATE oraculo_mensagem SET arquivo_midia = 'media/t/1/image/hash', \
         mimetype_midia = 'image/jpeg', tamanho_midia = $2 WHERE id = $1",
    )
    .bind(msg.id)
    .bind(BYTES)
    .execute(&mut **tx)
    .await
    .unwrap();
    Cenario {
        ctx,
        origem,
        mensagem_id: msg.id,
    }
}

async fn abrir_varios(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    quantos: usize,
) -> Vec<i32> {
    let mut ids = Vec::new();
    for i in 0..quantos {
        ids.push(
            abrir_atendimento(
                tx,
                ctx,
                &format!("551198888000{i}"),
                &format!("Destino {i}"),
                None,
            )
            .await,
        );
    }
    ids
}

fn pedido(cenario: &Cenario, destinos: &[i32]) -> Pedido {
    Pedido {
        mensagem_ids: vec![cenario.mensagem_id],
        atendimento_ids: destinos.to_vec(),
        legenda: Some("segue a foto".into()),
        action_id: Uuid::now_v7(),
    }
}

fn copiado(c: &Cenario, ids: &[i32]) -> Conferido {
    Conferido {
        midias: vec![MidiaConferida {
            mensagem_id: c.mensagem_id,
            categoria: "image".into(),
            bytes: BYTES,
        }],
        atendimento_ids: ids.to_vec(),
    }
}

/// Texto do contato ou do atendente, com o horário em segundos atrás.
async fn escrever(
    tx: &mut Transaction<'_, Postgres>,
    c: &Cenario,
    tipo: &str,
    texto: &str,
    remetente: &str,
    segundos_atras: i64,
) -> i32 {
    PostgresMensagemRepository
        .criar(
            tx,
            &c.ctx,
            NovaMensagem {
                timestamp: Some(chrono::Utc::now() - chrono::Duration::seconds(segundos_atras)),
                ..NovaMensagem::nova(c.origem, tipo, texto, remetente)
            },
        )
        .await
        .unwrap()
        .id
}

fn resultados(g: Gravacao) -> Vec<ResultadoDoDestino> {
    match g {
        Gravacao::Gravado { resultados, .. } => resultados,
        Gravacao::Recusado(r) => panic!("recusado: {r}"),
    }
}

#[tokio::test]
async fn cinco_destinos_geram_cinco_mensagens_com_horarios_crescentes() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 5).await;
    let p = pedido(&c, &destinos);
    let politica = Politica::default();

    let Preparacao::Pronto {
        midias,
        copias,
        aceitos,
        recusados,
    } = preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap()
    else {
        panic!("deveria estar pronto");
    };
    assert_eq!(midias.len(), 1);
    assert_eq!(midias[0].chave, "media/t/1/image/hash");
    assert_eq!(aceitos, destinos);
    assert_eq!(copias.len(), 5);
    assert!(recusados.is_empty());

    let r = resultados(
        gravar(
            &mut tx,
            &c.ctx,
            &p,
            &copiado(&c, &destinos),
            &politica,
            "tp",
        )
        .await
        .unwrap(),
    );
    assert_eq!(r.len(), 5);
    assert!(r.iter().all(|x| x.aceito && x.message_id > 0));

    // A mídia gravada aponta para a cópia, não para o arquivo de origem.
    let linhas: Vec<LinhaEncaminhada> = sqlx::query_as(
        "SELECT atendimento_id, arquivo_midia, encaminhamento_id, encaminhada_de_id, conteudo \
           FROM oraculo_mensagem WHERE tenant_id = $1 AND encaminhamento_id IS NOT NULL \
          ORDER BY id",
    )
    .bind(c.ctx.tenant_id)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(linhas.len(), 5);
    for (linha, copia) in linhas.iter().zip(&copias) {
        assert_eq!((linha.0, &linha.1), (copia.atendimento_id, &copia.chave));
        assert_eq!(linha.2, Some(p.action_id));
        assert_eq!(linha.3, Some(c.mensagem_id));
        assert_eq!(linha.4, "segue a foto");
    }

    // Um evento por mensagem, de 3 a 7 s um do outro, com o selo.
    let eventos: Vec<(chrono::DateTime<chrono::Utc>, Vec<u8>)> = sqlx::query_as(
        "SELECT disponivel_em, payload FROM outbox \
          WHERE tenant_id = $1 AND disponivel_em IS NOT NULL ORDER BY disponivel_em",
    )
    .bind(c.ctx.tenant_id)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(eventos.len(), 5);
    for par in eventos.windows(2) {
        let ms = (par[1].0 - par[0].0).num_milliseconds();
        assert!((3_000..=7_000).contains(&ms), "intervalo de {ms} ms");
    }
    for (_, payload) in &eventos {
        let v: serde_json::Value = serde_json::from_slice(payload).unwrap();
        assert_eq!(
            v["midia"]["encaminhada"], true,
            "a mídia veio de um contato"
        );
        assert_eq!(v["midia"]["legenda"], "segue a foto");
    }

    // O armazenamento conta as cinco cópias.
    let uso: i64 =
        sqlx::query_scalar("SELECT total_bytes FROM tenants_storage_usage WHERE tenant_id = $1")
            .bind(c.ctx.tenant_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(uso, BYTES * 5);

    // O lote seguinte entra depois do último agendado.
    let ultimo = eventos.last().unwrap().0;
    let outro = pedido(&c, &destinos[..1]);
    resultados(
        gravar(
            &mut tx,
            &c.ctx,
            &outro,
            &copiado(&c, &destinos[..1]),
            &politica,
            "tp",
        )
        .await
        .unwrap(),
    );
    let novo: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT MAX(disponivel_em) FROM outbox WHERE tenant_id = $1")
            .bind(c.ctx.tenant_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert!((novo - ultimo).num_milliseconds() >= 3_000);

    // D10: encaminhar não assume, não muda a situação nem conta resposta.
    let (status, dono, resposta): (String, Option<i32>, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as(
            "SELECT status, atendente_humano_id, data_primeira_resposta \
               FROM oraculo_atendimento WHERE id = $1",
        )
        .bind(destinos[0])
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(status, "fila");
    assert!(dono.is_none() && resposta.is_none());
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn destino_que_nao_pode_receber_volta_com_motivo_e_os_demais_seguem() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    // Atendimento de outro tenant: responde como inexistente.
    let outro = criar_tenant_para_teste(&mut tx, "Outro Tenant").await;
    configurar_tenant_transacao(&mut tx, outro.id).await;
    let ctx_outro = criar_contexto_teste(outro.id);
    let alheio = abrir_atendimento(&mut tx, &ctx_outro, "5511977770000", "Alheio", None).await;

    let mut c = montar(&mut tx).await;
    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &c.ctx, "Vendas", None)
        .await
        .unwrap();
    let fluxo = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &c.ctx, depto.id, "Restrito", None)
        .await
        .unwrap();
    let restrito =
        abrir_atendimento(&mut tx, &c.ctx, "5511966660000", "Restrito", Some(fluxo.id)).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 2).await;
    mudar_status(&mut tx, destinos[1], "resolvido").await;

    c.ctx.user_scopes = vec!["atendimentos:read".into(), "atendimentos:write".into()];
    c.ctx.flow_permissions = vec![];
    let p = pedido(&c, &[alheio, restrito, destinos[1], c.origem, destinos[0]]);
    let r = resultados(
        gravar(
            &mut tx,
            &c.ctx,
            &p,
            &copiado(&c, &p.atendimento_ids),
            &Politica::default(),
            "tp",
        )
        .await
        .unwrap(),
    );
    let motivos: Vec<&str> = r.iter().map(|x| x.motivo.as_str()).collect();
    assert_eq!(
        motivos,
        [
            "Você não tem acesso a este atendimento",
            "Você não tem acesso a este atendimento",
            "O atendimento já foi encerrado",
            "A mensagem já está neste atendimento",
            "",
        ]
    );
    assert!(r[4].aceito && r[..4].iter().all(|x| !x.aceito && x.message_id == 0));

    // Aceito na preparação, mas sem cópia: recusado com motivo próprio.
    let sem_copia = pedido(&c, &destinos[..1]);
    let g = gravar(
        &mut tx,
        &c.ctx,
        &sem_copia,
        &copiado(&c, &[]),
        &Politica::default(),
        "tp",
    )
    .await
    .unwrap();
    assert!(matches!(
        g,
        Gravacao::Gravado {
            gravado_de: None,
            ..
        }
    ));
    assert_eq!(resultados(g)[0].motivo, "Não foi possível copiar o arquivo");
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn contato_sem_conexao_de_whatsapp_e_recusado() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 1).await;
    sqlx::query("UPDATE whatsapp_instance SET active = false WHERE tenant_id = $1")
        .bind(c.ctx.tenant_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let Preparacao::Pronto {
        copias, recusados, ..
    } = preparar(
        &mut tx,
        &c.ctx,
        &pedido(&c, &destinos),
        &Politica::default(),
    )
    .await
    .unwrap()
    else {
        panic!("deveria devolver o destino recusado");
    };
    assert!(copias.is_empty());
    assert_eq!(
        recusados[0].motivo,
        "O contato não tem conexão de WhatsApp ativa"
    );
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn origem_sem_acesso_expirada_ou_de_tipo_recusado_nao_encaminha() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 1).await;
    let politica = Politica::default();

    let recusa = |p: Preparacao| match p {
        Preparacao::Recusado(r) => r,
        outro => panic!("deveria recusar: {outro:?}"),
    };
    let p = pedido(&c, &destinos);

    sqlx::query("UPDATE oraculo_mensagem SET mimetype_midia = 'video/webm' WHERE id = $1")
        .bind(c.mensagem_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        recusa(preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap()),
        Recusa::TipoNaoAceito
    );

    sqlx::query(
        "UPDATE oraculo_mensagem SET mimetype_midia = 'image/jpeg', midia_purgada_em = NOW() \
          WHERE id = $1",
    )
    .bind(c.mensagem_id)
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        recusa(preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap()),
        Recusa::ArquivoExpirado
    );
    assert!(matches!(
        listar_destinos(&mut tx, &c.ctx, c.mensagem_id, "", 20)
            .await
            .unwrap(),
        Err(Recusa::ArquivoExpirado)
    ));

    // Origem num fluxo que o usuário não enxerga.
    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &c.ctx, "Vendas", None)
        .await
        .unwrap();
    let fluxo = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &c.ctx, depto.id, "Restrito", None)
        .await
        .unwrap();
    sqlx::query("UPDATE oraculo_atendimento SET fluxo_atendimento_id = $2 WHERE id = $1")
        .bind(c.origem)
        .bind(fluxo.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let atendente = RequestContext {
        user_scopes: vec!["atendimentos:write".into()],
        flow_permissions: vec![],
        ..c.ctx.clone()
    };
    assert!(matches!(
        preparar(&mut tx, &atendente, &p, &politica).await,
        Err(DbError::PermissionDenied)
    ));

    // Só leitura não encaminha nem lista destinos.
    let leitor = RequestContext {
        user_scopes: vec!["atendimentos:read".into()],
        ..c.ctx.clone()
    };
    assert!(matches!(
        listar_destinos(&mut tx, &leitor, c.mensagem_id, "", 20).await,
        Err(DbError::PermissionDenied)
    ));
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn cota_e_teto_estourados_recusam_antes_de_copiar() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 3).await;
    let politica = Politica {
        teto_por_hora: 2,
        ..Politica::default()
    };

    assert!(matches!(
        preparar(&mut tx, &c.ctx, &pedido(&c, &destinos), &politica)
            .await
            .unwrap(),
        Preparacao::Recusado(Recusa::EnviosDemais { envios: 3, teto: 2 })
    ));
    let dois = pedido(&c, &destinos[..2]);
    resultados(
        gravar(
            &mut tx,
            &c.ctx,
            &dois,
            &copiado(&c, &destinos[..2]),
            &politica,
            "tp",
        )
        .await
        .unwrap(),
    );
    // O teto vale também na gravação, com o que já saiu na última hora.
    assert!(matches!(
        gravar(
            &mut tx,
            &c.ctx,
            &pedido(&c, &destinos[2..]),
            &copiado(&c, &destinos[2..]),
            &politica,
            "tp",
        )
        .await
        .unwrap(),
        Gravacao::Recusado(Recusa::LimitePorHora)
    ));

    // Cota: o plano comporta mais uma cópia, não três.
    let plano: i32 = sqlx::query_scalar(
        "INSERT INTO tenants_plan (name, price, max_storage_bytes) \
         VALUES ($1, 0, $2) RETURNING id",
    )
    .bind(format!("enc-{}", Uuid::new_v4()))
    .bind(BYTES * 3)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO tenants_subscription (tenant_id, plan_id) VALUES ($1, $2)")
        .bind(c.ctx.tenant_id)
        .bind(plano)
        .execute(&mut *tx)
        .await
        .unwrap();
    let folgada = Politica::default();
    assert!(matches!(
        preparar(&mut tx, &c.ctx, &pedido(&c, &destinos), &folgada)
            .await
            .unwrap(),
        Preparacao::Recusado(Recusa::Armazenamento)
    ));
    assert!(matches!(
        preparar(&mut tx, &c.ctx, &pedido(&c, &destinos[..1]), &folgada)
            .await
            .unwrap(),
        Preparacao::Pronto { .. }
    ));
    tx.rollback().await.unwrap();
}

/// Seleção de texto, foto e texto: cada destino recebe as três na ordem da
/// conversa, mesmo marcadas fora dela, e um atendimento por vez.
#[tokio::test]
async fn selecao_sai_na_ordem_da_conversa_e_inteira_por_destino() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    sqlx::query(
        "UPDATE oraculo_mensagem SET conteudo = 'olha a foto', \
         timestamp = NOW() - INTERVAL '30 seconds' WHERE id = $1",
    )
    .bind(c.mensagem_id)
    .execute(&mut *tx)
    .await
    .unwrap();
    // Gravada por último, mas a mais antiga da conversa.
    let resposta = escrever(&mut tx, &c, "texto", "vou verificar", "atendente", 10).await;
    let pergunta = escrever(&mut tx, &c, "texto", "bom dia", "5511999990000", 60).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 2).await;
    let p = Pedido {
        mensagem_ids: vec![resposta, c.mensagem_id, pergunta],
        legenda: None,
        ..pedido(&c, &destinos)
    };
    let politica = Politica::default();

    let Preparacao::Pronto { midias, copias, .. } =
        preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap()
    else {
        panic!("deveria estar pronto");
    };
    assert_eq!((midias.len(), copias.len()), (1, 2), "só a foto é copiada");

    let r = resultados(
        gravar(
            &mut tx,
            &c.ctx,
            &p,
            &copiado(&c, &destinos),
            &politica,
            "tp",
        )
        .await
        .unwrap(),
    );
    assert!(r.iter().all(|x| x.aceito && x.message_ids.len() == 3));
    assert_eq!(r[0].message_id, r[0].message_ids[0]);

    let eventos: Vec<(chrono::DateTime<chrono::Utc>, Vec<u8>)> = sqlx::query_as(
        "SELECT disponivel_em, payload FROM outbox \
          WHERE tenant_id = $1 AND disponivel_em IS NOT NULL ORDER BY disponivel_em",
    )
    .bind(c.ctx.tenant_id)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    for par in eventos.windows(2) {
        let ms = (par[1].0 - par[0].0).num_milliseconds();
        assert!((3_000..=7_000).contains(&ms), "intervalo de {ms} ms");
    }
    let eventos: Vec<serde_json::Value> = eventos
        .iter()
        .map(|(_, payload)| serde_json::from_slice(payload).unwrap())
        .collect();
    let ids: Vec<i32> = eventos
        .iter()
        .map(|e| e["message_id"].as_str().unwrap().parse().unwrap())
        .collect();
    assert_eq!(
        ids,
        [r[0].message_ids.clone(), r[1].message_ids.clone()].concat()
    );

    let [bom_dia, foto, retorno] = &eventos[..3] else {
        panic!("três eventos por destino");
    };
    assert_eq!(bom_dia["content"], "bom dia");
    assert!(bom_dia.get("midia").is_none(), "texto vai como texto");
    assert_eq!(bom_dia["encaminhada"], true, "o texto veio do contato");
    assert_eq!(foto["midia"]["legenda"], "olha a foto", "legenda original");
    assert_eq!(foto["midia"]["encaminhada"], true);
    assert_eq!(retorno["content"], "vou verificar");
    assert!(
        retorno.get("encaminhada").is_none(),
        "texto próprio sai sem selo"
    );

    // Na conversa do destino as três levam o lote e a origem.
    let gravadas: Vec<(String, Option<Uuid>, Option<i32>)> = sqlx::query_as(
        "SELECT conteudo, encaminhamento_id, encaminhada_de_id FROM oraculo_mensagem \
          WHERE atendimento_id = $1 ORDER BY timestamp, id",
    )
    .bind(destinos[0])
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let esperado = [
        ("bom dia", pergunta),
        ("olha a foto", c.mensagem_id),
        ("vou verificar", resposta),
    ]
    .map(|(texto, origem)| (texto.to_string(), Some(p.action_id), Some(origem)));
    assert_eq!(gravadas, esperado);
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn selecao_que_nao_pode_ir_inteira_e_recusada() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 2).await;
    let politica = Politica::default();
    let texto = escrever(&mut tx, &c, "texto", "oi", "atendente", 5).await;
    let contato = escrever(&mut tx, &c, "contato", "Fulano", "5511999990000", 4).await;
    let com = |ids: Vec<i32>| Pedido {
        mensagem_ids: ids,
        legenda: None,
        ..pedido(&c, &destinos)
    };
    let recusa = |p: Preparacao| match p {
        Preparacao::Recusado(r) => r,
        outro => panic!("deveria recusar: {outro:?}"),
    };

    let p = com(vec![texto, contato]);
    assert_eq!(
        recusa(preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap()),
        Recusa::TipoNaoAceitoNaSelecao
    );

    // Mensagem de outra conversa não entra na mesma seleção.
    let alheia = PostgresMensagemRepository
        .criar(
            &mut tx,
            &c.ctx,
            NovaMensagem::nova(destinos[0], "texto", "outra", "atendente"),
        )
        .await
        .unwrap()
        .id;
    let p = com(vec![texto, alheia]);
    assert_eq!(
        recusa(preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap()),
        Recusa::ConversasDiferentes
    );
    // Id que não existe derruba o pedido em vez de sumir da seleção.
    assert!(matches!(
        preparar(&mut tx, &c.ctx, &com(vec![texto, i32::MAX]), &politica).await,
        Err(DbError::NotFound)
    ));

    // O teto conta mensagens vezes destinos.
    let apertada = Politica {
        teto_por_hora: 3,
        ..politica
    };
    let p = com(vec![texto, c.mensagem_id]);
    assert_eq!(
        recusa(preparar(&mut tx, &c.ctx, &p, &apertada).await.unwrap()),
        Recusa::EnviosDemais { envios: 4, teto: 3 }
    );

    // Texto não tem legenda para trocar: a rota de uma mídia o recusa.
    let p = Pedido {
        legenda: Some(String::new()),
        ..com(vec![texto])
    };
    assert_eq!(
        recusa(preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap()),
        Recusa::TipoNaoAceito
    );

    // Mídia sem conferência não é gravada, nem o texto que a acompanha.
    let p = com(vec![texto, c.mensagem_id]);
    let sem_conferencia = Conferido {
        midias: vec![],
        atendimento_ids: destinos.clone(),
    };
    assert!(matches!(
        gravar(&mut tx, &c.ctx, &p, &sem_conferencia, &politica, "tp")
            .await
            .unwrap(),
        Gravacao::Recusado(Recusa::ArquivoExpirado)
    ));
    let gravadas: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM oraculo_mensagem WHERE encaminhamento_id = $1")
            .bind(p.action_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(gravadas, 0);
    tx.rollback().await.unwrap();
}

/// Clique duplo: o mesmo `action_id` em duas conexões ao mesmo tempo grava um
/// lote só, e as duas respostas são iguais.
#[tokio::test]
async fn mesmo_action_id_em_paralelo_cria_um_lote_so() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    let destinos = abrir_varios(&mut tx, &c.ctx, 2).await;
    tx.commit().await.unwrap();

    let p = pedido(&c, &destinos);
    let copia = copiado(&c, &destinos);
    let politica = Politica::default();
    let enviar = || {
        let (ctx, p, copia) = (c.ctx.clone(), p.clone(), copia.clone());
        run_in_tenant_transaction(&pool, ctx.tenant_id, move |mut tx| async move {
            let g = gravar(&mut tx, &ctx, &p, &copia, &politica, "tp").await?;
            Ok((g, tx))
        })
    };
    let (a, b) = tokio::join!(enviar(), enviar());
    let (a, b) = (a.unwrap(), b.unwrap());
    let novos = [&a, &b]
        .iter()
        .filter(|g| {
            matches!(
                g,
                Gravacao::Gravado {
                    gravado_de: Some(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(novos, 1, "só um dos dois gravou");
    assert_eq!(resultados(a), resultados(b));

    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, c.ctx.tenant_id).await;
    let total: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM oraculo_mensagem WHERE encaminhamento_id = $1")
            .bind(p.action_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(total, 2);
    assert!(matches!(
        preparar(&mut tx, &c.ctx, &p, &politica).await.unwrap(),
        Preparacao::JaAplicado(r) if r.len() == 2
    ));
    // Tira da fila o que o teste deixou gravado.
    sqlx::query("DELETE FROM outbox WHERE tenant_id = $1")
        .bind(c.ctx.tenant_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn busca_acha_por_nome_sem_acento_e_por_numero_com_mascara() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let c = montar(&mut tx).await;
    let jose = abrir_atendimento(&mut tx, &c.ctx, "5511987654321", "José Antônio", None).await;
    let maria = abrir_atendimento(&mut tx, &c.ctx, "558897141275", "Maria", None).await;
    let fechado = abrir_atendimento(&mut tx, &c.ctx, "5511944440000", "José Fechado", None).await;
    mudar_status(&mut tx, fechado, "resolvido").await;
    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &c.ctx, "Vendas", None)
        .await
        .unwrap();
    let fluxo = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &c.ctx, depto.id, "Restrito", None)
        .await
        .unwrap();
    // O mais recente é o que o atendente não enxerga: com o filtro depois do
    // limite, ele ocuparia a vaga e a lista voltaria vazia.
    let restrito = abrir_atendimento(
        &mut tx,
        &c.ctx,
        "5511933330000",
        "José Restrito",
        Some(fluxo.id),
    )
    .await;
    sqlx::query(
        "UPDATE oraculo_atendimento SET data_ultima_mensagem = NOW() + INTERVAL '1 hour' \
          WHERE id = $1",
    )
    .bind(restrito)
    .execute(&mut *tx)
    .await
    .unwrap();
    let atendente = RequestContext {
        user_scopes: vec!["atendimentos:write".into()],
        flow_permissions: vec![],
        ..c.ctx.clone()
    };

    for (busca, limite, esperado) in [
        ("jose antonio", 20, vec![jose]),
        ("ANTÔNIO", 20, vec![jose]),
        ("(11) 98765-4321", 20, vec![jose]),
        ("+55 11 98765", 20, vec![jose]),
        // Gravado sem o nono dígito, digitado com ele.
        ("(88) 99714-1275", 20, vec![maria]),
        ("jose", 1, vec![jose]),
        ("%", 20, vec![]),
        ("ninguem", 20, vec![]),
    ] {
        let achados: Vec<i32> = listar_destinos(&mut tx, &atendente, c.mensagem_id, busca, limite)
            .await
            .unwrap()
            .unwrap()
            .into_iter()
            .map(|d| d.atendimento_id)
            .collect();
        assert_eq!(achados, esperado, "busca {busca:?}");
    }

    // Sem busca: os abertos visíveis, sem a conversa de origem.
    let mut todos: Vec<i32> = listar_destinos(&mut tx, &atendente, c.mensagem_id, "", 20)
        .await
        .unwrap()
        .unwrap()
        .into_iter()
        .map(|d| d.atendimento_id)
        .collect();
    todos.sort_unstable();
    assert_eq!(todos, vec![jose, maria]);
    tx.rollback().await.unwrap();
}
