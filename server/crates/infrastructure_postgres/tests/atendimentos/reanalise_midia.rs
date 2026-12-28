//! Fila da reanálise de mídia: quem entra, a ordem, as esperas e o que nunca é
//! sobrescrito.

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::{
        atendimentos::{AtendimentoRepository, PostgresAtendimentoRepository},
        mensagens::{MensagemRepository, NovaMensagem, PostgresMensagemRepository},
        reanalise_midia::{registrar, reservar, ResultadoReanalise, MAX_TENTATIVAS},
    },
    clientes::contatos::{ContatoRepository, PostgresContatoRepository},
    RequestContext,
};
use sqlx::{Postgres, Transaction};

const TELEFONE: &str = "5511950000377";

async fn conversa(tx: &mut Transaction<'_, Postgres>) -> (RequestContext, i32) {
    let tenant = criar_tenant_para_teste(tx, "Tenant Reanálise").await;
    configurar_tenant_transacao(tx, tenant.id).await;
    let mut ctx = criar_contexto_teste(tenant.id);
    // O escopo do scheduler, que varre todas as empresas.
    ctx.user_scopes.push("operacional:admin".into());
    let contato = PostgresContatoRepository
        .salvar(tx, &ctx, TELEFONE, Some("Contato"))
        .await
        .unwrap();
    let atendimento = PostgresAtendimentoRepository
        .criar(tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();
    (ctx, atendimento.id)
}

/// Mensagem com arquivo guardado, recebida há `minutos`.
async fn midia(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento: i32,
    tipo: &str,
    remetente: &str,
    minutos: i32,
) -> i32 {
    let id = PostgresMensagemRepository
        .criar(
            tx,
            ctx,
            NovaMensagem::nova(atendimento, tipo, "", remetente),
        )
        .await
        .unwrap()
        .id;
    sqlx::query(
        "UPDATE oraculo_mensagem SET arquivo_midia = 'media/t/1/' || id,
                timestamp = NOW() - make_interval(mins => $2) WHERE id = $1",
    )
    .bind(id)
    .bind(minutos)
    .execute(&mut **tx)
    .await
    .unwrap();
    id
}

async fn ids_reservados(tx: &mut Transaction<'_, Postgres>, ctx: &RequestContext) -> Vec<i32> {
    let tipos = ["audio", "imagem", "video"].map(String::from);
    reservar(tx, ctx, 10, &tipos, 30)
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect()
}

/// Faz a espera vencer, como se o tempo tivesse passado.
async fn vencer_espera(tx: &mut Transaction<'_, Postgres>, id: i32) {
    sqlx::query("UPDATE oraculo_mensagem SET midia_analise_proxima_em = NOW() WHERE id = $1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .unwrap();
}

#[tokio::test]
async fn so_entra_na_fila_midia_do_cliente_guardada_e_sem_descricao() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let (ctx, conversa) = conversa(&mut tx).await;
    let dia = 24 * 60;

    let audio = midia(&mut tx, &ctx, conversa, "audio", TELEFONE, dia).await;
    let imagem = midia(&mut tx, &ctx, conversa, "imagem", TELEFONE, 16).await;
    // Ficam de fora: recém-chegada (a análise normal pode estar em curso), do
    // atendente, documento, figurinha e a que já venceu a retenção.
    midia(&mut tx, &ctx, conversa, "imagem", TELEFONE, 14).await;
    midia(&mut tx, &ctx, conversa, "audio", "atendente", dia).await;
    midia(&mut tx, &ctx, conversa, "documento", TELEFONE, dia).await;
    midia(&mut tx, &ctx, conversa, "sticker", TELEFONE, dia).await;
    midia(&mut tx, &ctx, conversa, "audio", TELEFONE, 31 * dia).await;
    let purgada = midia(&mut tx, &ctx, conversa, "audio", TELEFONE, dia).await;
    PostgresMensagemRepository
        .marcar_midia_purgada(&mut tx, &ctx, purgada)
        .await
        .unwrap();
    let analisada = midia(&mut tx, &ctx, conversa, "audio", TELEFONE, dia).await;
    sqlx::query("UPDATE oraculo_mensagem SET analise_midia = 'já tem' WHERE id = $1")
        .bind(analisada)
        .execute(&mut *tx)
        .await
        .unwrap();

    // Só o tipo pedido.
    let visao = reservar(&mut tx, &ctx, 10, &["video".to_string()], 30)
        .await
        .unwrap();
    assert!(visao.is_empty());
    assert_eq!(ids_reservados(&mut tx, &ctx).await, vec![audio, imagem]);
    // Reservadas: um segundo lote não as pega de novo.
    assert!(ids_reservados(&mut tx, &ctx).await.is_empty());
}

#[tokio::test]
async fn a_descricao_e_gravada_uma_vez_e_nunca_sobrescreve() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let (ctx, conversa) = conversa(&mut tx).await;
    let id = midia(&mut tx, &ctx, conversa, "imagem", TELEFONE, 60).await;
    let com = |texto: &str| ResultadoReanalise::Analisada {
        analise: texto.into(),
        resumo: "r".into(),
    };

    let primeira = registrar(&mut tx, &ctx, id, &com("primeira"))
        .await
        .unwrap();
    assert_eq!(primeira.as_deref(), Some("reanalisada"));
    let segunda = registrar(&mut tx, &ctx, id, &com("segunda")).await.unwrap();
    assert_eq!(segunda, None);
    let (analise,): (String,) =
        sqlx::query_as("SELECT analise_midia FROM oraculo_mensagem WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(analise, "primeira");
    vencer_espera(&mut tx, id).await;
    assert!(ids_reservados(&mut tx, &ctx).await.is_empty());
}

#[tokio::test]
async fn falha_espera_cada_vez_mais_e_encerra_na_quinta() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let (ctx, conversa) = conversa(&mut tx).await;
    let id = midia(&mut tx, &ctx, conversa, "audio", TELEFONE, 60).await;
    let falhou = |definitiva| ResultadoReanalise::Falhou {
        motivo: "indisponivel".into(),
        definitiva,
    };

    // Falta de crédito adia sem gastar tentativa, e só a fila dos tipos pedidos.
    let vizinho = midia(&mut tx, &ctx, conversa, "audio", TELEFONE, 50).await;
    let imagem = midia(&mut tx, &ctx, conversa, "imagem", TELEFONE, 40).await;
    let adiada = ResultadoReanalise::Adiada {
        motivo: "sem_credito".into(),
        minutos: 60,
        tipos: vec!["audio".into()],
    };
    let estado = registrar(&mut tx, &ctx, id, &adiada).await.unwrap();
    assert_eq!(estado.as_deref(), Some("pendente"));
    assert_eq!(ids_reservados(&mut tx, &ctx).await, vec![imagem]);
    for resolvida in [vizinho, imagem] {
        registrar(&mut tx, &ctx, resolvida, &falhou(true))
            .await
            .unwrap();
    }

    for (tentativa, espera_min) in [(1, 30), (2, 120), (3, 720), (4, 1440)] {
        vencer_espera(&mut tx, id).await;
        assert_eq!(ids_reservados(&mut tx, &ctx).await, vec![id]);
        let estado = registrar(&mut tx, &ctx, id, &falhou(false)).await.unwrap();
        assert_eq!(estado.as_deref(), Some("pendente"));
        let (tentativas, minutos): (i16, i32) = sqlx::query_as(
            "SELECT midia_analise_tentativas,
                    (EXTRACT(EPOCH FROM midia_analise_proxima_em - NOW()) / 60)::int
             FROM oraculo_mensagem WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!((tentativas, minutos), (tentativa, espera_min));
    }
    let estado = registrar(&mut tx, &ctx, id, &falhou(false)).await.unwrap();
    assert_eq!(
        estado.as_deref(),
        Some("falhou"),
        "a {MAX_TENTATIVAS}ª encerra"
    );
    vencer_espera(&mut tx, id).await;
    assert!(ids_reservados(&mut tx, &ctx).await.is_empty());

    // Falha definitiva encerra na primeira.
    let outra = midia(&mut tx, &ctx, conversa, "audio", TELEFONE, 60).await;
    let estado = registrar(&mut tx, &ctx, outra, &falhou(true))
        .await
        .unwrap();
    assert_eq!(estado.as_deref(), Some("falhou"));
}
