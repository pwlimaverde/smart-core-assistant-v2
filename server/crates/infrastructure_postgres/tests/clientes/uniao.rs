//! Plano 47, F5 — juntar dois contatos, desfazer e sugerir, contra o banco real.
//! Dados sintéticos.

use super::reformulacao::{conexao_de, criar_empresa};
use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste,
    obter_admin_pool_teste, obter_pool_teste,
};
use domain_contatos::uniao::{Escolhas, Lado};
use infrastructure_postgres::atendimentos::atendimentos::conversa_da_mensagem;
use infrastructure_postgres::atendimentos::mensagens::resolver_destino_do_atendimento;
use infrastructure_postgres::clientes::clientes as repo_cliente;
use infrastructure_postgres::clientes::contato_emails;
use infrastructure_postgres::clientes::contato_numeros;
use infrastructure_postgres::clientes::contatos::{ContatoRepository, PostgresContatoRepository};
use infrastructure_postgres::clientes::uniao::{self, DesfechoReversao, DesfechoUniao};
use infrastructure_postgres::exclusao::{self, TipoExcluivel};
use infrastructure_postgres::integracoes::whitelist;
use infrastructure_postgres::RequestContext;
use sqlx::{Postgres, Transaction};

type Tx<'a> = Transaction<'a, Postgres>;

const TABELAS: [&str; 8] = [
    "oraculo_contato",
    "oraculo_contato_telefone",
    "oraculo_contato_email",
    "oraculo_cliente_contatos",
    "oraculo_atendimento",
    "whatsapp_contact",
    "whatsapp_whitelist",
    "contato_nome_historico",
];

/// Tudo o que é dos contatos do tenant, linha a linha.
async fn estado(tx: &mut Tx<'_>, ctx: &RequestContext) -> Vec<(&'static str, Vec<String>)> {
    let mut r = Vec::new();
    for tabela in TABELAS {
        let sql = format!(
            "SELECT to_jsonb(x)::text FROM {tabela} x WHERE x.tenant_id = $1 ORDER BY x.id"
        );
        let linhas = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(ctx.tenant_id)
            .fetch_all(&mut **tx)
            .await
            .unwrap();
        r.push((tabela, linhas));
    }
    r
}

async fn contato(tx: &mut Tx<'_>, ctx: &RequestContext, telefone: &str, nome: &str) -> i32 {
    PostgresContatoRepository
        .salvar(tx, ctx, telefone, Some(nome))
        .await
        .unwrap()
        .id
}

async fn conversa(tx: &mut Tx<'_>, ctx: &RequestContext, telefone: &str) -> (i32, i32) {
    let c = conversa_da_mensagem(tx, ctx, telefone, None, None)
        .await
        .unwrap();
    (c.contato_id, c.atendimento.id)
}

async fn juntar(tx: &mut Tx<'_>, ctx: &RequestContext, principal: i32, unido: i32) -> i32 {
    let previa = uniao::prever(tx, ctx, principal, unido)
        .await
        .unwrap()
        .expect("os dois existem");
    match uniao::juntar(tx, ctx, principal, unido, &Escolhas::new(), &previa.resumo)
        .await
        .unwrap()
    {
        DesfechoUniao::Feita(r) => r.uniao_id,
        outro => panic!("devia juntar: {outro:?}"),
    }
}

/// Juntar leva tudo ao principal, cada conversa segue no seu número, e desfazer
/// devolve o estado de antes, tabela por tabela. Depois de mensagem e edição
/// novas, o desfazer respeita o que mudou.
#[tokio::test]
async fn test_juntar_e_desfazer() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F5a").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let (a, b) = ("5511988880001", "5511977770002");
    let ana = contato(&mut tx, &ctx, a, "Ana Exemplo").await;
    let ana2 = contato(&mut tx, &ctx, b, "Ana Trabalho").await;
    let (con_a, con_b) = (
        conexao_de(&mut tx, &ctx, a, ana).await,
        conexao_de(&mut tx, &ctx, b, ana2).await,
    );
    let (_, conversa_a) = conversa(&mut tx, &ctx, a).await;
    let (_, conversa_b) = conversa(&mut tx, &ctx, b).await;
    let (em1, em2) = (
        criar_empresa(&mut tx, &ctx, "Empresa Um").await,
        criar_empresa(&mut tx, &ctx, "Empresa Dois").await,
    );
    for (empresa, quem) in [(em1, ana), (em1, ana2), (em2, ana2)] {
        repo_cliente::vincular_contato(&mut tx, &ctx, empresa, quem, true)
            .await
            .unwrap();
    }
    for (quem, email) in [
        (ana, "ana@exemplo.com"),
        (ana2, "Ana@Exemplo.com"),
        (ana2, "ana@trabalho.com"),
    ] {
        contato_emails::adicionar(&mut tx, &ctx, quem, email, "trabalho", false)
            .await
            .unwrap();
    }
    sqlx::query(
        "UPDATE oraculo_contato
            SET observacoes = 'Nota de ' || id, ia_ativa = (id = $2),
                cargo = CASE WHEN id = $3 THEN 'Compradora' END
          WHERE tenant_id = $1",
    )
    .bind(tenant.id)
    .bind(ana)
    .bind(ana2)
    .execute(&mut *tx)
    .await
    .unwrap();
    whitelist::definir_para_contato(&mut tx, &ctx, ana2, true, false)
        .await
        .unwrap();
    let antes = estado(&mut tx, &ctx).await;

    let previa = uniao::prever(&mut tx, &ctx, ana, ana2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(previa.conflitos.len(), 1);
    assert_eq!(previa.conflitos[0].campo, "nome");
    assert!(!previa.ia_ativa, "IA diferente fica desligada");
    assert_eq!(previa.unido["conversas"], 1);
    assert_eq!(previa.unido["com_numero_ignorado"], true);
    assert_eq!(
        uniao::juntar(&mut tx, &ctx, ana, ana2, &Escolhas::new(), "outro estado")
            .await
            .unwrap(),
        DesfechoUniao::Mudou
    );
    assert_eq!(
        estado(&mut tx, &ctx).await,
        antes,
        "recusada não grava nada"
    );

    let escolhas = Escolhas::from([("nome".to_string(), Lado::Unido)]);
    let DesfechoUniao::Feita(feita) =
        uniao::juntar(&mut tx, &ctx, ana, ana2, &escolhas, &previa.resumo)
            .await
            .unwrap()
    else {
        panic!("a prévia confere");
    };
    assert_eq!(
        (feita.conversas, feita.numeros, feita.emails, feita.empresas),
        (1, 1, 1, 1),
        "o e-mail e a empresa que os dois tinham não se repetem"
    );
    let ficha = PostgresContatoRepository
        .buscar_por_id(&mut tx, &ctx, ana)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ficha.nome_contato.as_deref(), Some("Ana Trabalho"));
    assert_eq!(ficha.cargo.as_deref(), Some("Compradora"));
    assert_eq!(ficha.telefone.as_deref(), Some(a));
    assert_eq!(ficha.email.as_deref(), Some("ana@exemplo.com"));
    let obs = ficha.observacoes.unwrap();
    assert!(obs.contains(&format!("Nota de {ana}")) && obs.contains(&format!("Nota de {ana2}")));
    // Cada conversa responde pelo seu número e pela sua conexão.
    for (c, con, numero) in [(conversa_a, con_a, a), (conversa_b, con_b, b)] {
        assert_eq!(
            resolver_destino_do_atendimento(&mut tx, &ctx, c)
                .await
                .unwrap(),
            Some((con as i64, numero.to_string()))
        );
    }
    // Mensagem nova do segundo número, em qualquer forma, cai no unido.
    assert_eq!(
        conversa(&mut tx, &ctx, "551177770002").await,
        (ana, conversa_b)
    );
    assert!(
        exclusao::listar_excluidos(&mut tx, &ctx, Some(TipoExcluivel::Contato), 50)
            .await
            .unwrap()
            .is_empty(),
        "quem saiu numa junção não é um excluído"
    );

    // Nova junção e volta, sem nada no meio: o mesmo estado, tabela por tabela.
    // (A mensagem acima mexeu na última interação; o ponto de partida é outro.)
    let r = uniao::desfazer(&mut tx, &ctx, feita.uniao_id)
        .await
        .unwrap();
    assert!(
        matches!(r, DesfechoReversao::Desfeita { ref campos_mantidos, .. } if campos_mantidos.is_empty()),
        "{r:?}"
    );
    let antes = estado(&mut tx, &ctx).await;
    let uniao_id = juntar(&mut tx, &ctx, ana, ana2).await;
    assert_ne!(estado(&mut tx, &ctx).await, antes);
    uniao::desfazer(&mut tx, &ctx, uniao_id).await.unwrap();
    for (depois, antes) in estado(&mut tx, &ctx).await.iter().zip(&antes) {
        assert_eq!(depois, antes);
    }
    assert_eq!(
        uniao::desfazer(&mut tx, &ctx, uniao_id).await.unwrap(),
        DesfechoReversao::JaDesfeita
    );
    // A dupla desfeita não volta como sugestão, mas pode ser juntada à mão.
    assert!(uniao::sugerir(&mut tx, &ctx, 50).await.unwrap().is_empty());

    // Com vida depois da junção: conversa nova em cada número e uma edição.
    let uniao_id = juntar(&mut tx, &ctx, ana, ana2).await;
    sqlx::query("UPDATE oraculo_atendimento SET status = 'resolvido' WHERE tenant_id = $1")
        .bind(tenant.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let (_, nova_a) = conversa(&mut tx, &ctx, a).await;
    let (_, nova_b) = conversa(&mut tx, &ctx, b).await;
    sqlx::query("UPDATE oraculo_contato SET cargo = 'Gerente' WHERE id = $1")
        .bind(ana)
        .execute(&mut *tx)
        .await
        .unwrap();
    // O segundo número virou o principal: ao voltar, cada um fica com o seu.
    let segundo = contato_numeros::listar(&mut tx, &ctx, ana).await.unwrap()[1].id;
    contato_numeros::atualizar(&mut tx, &ctx, ana, segundo, None, true)
        .await
        .unwrap();
    let DesfechoReversao::Desfeita {
        campos_mantidos, ..
    } = uniao::desfazer(&mut tx, &ctx, uniao_id).await.unwrap()
    else {
        panic!("está no prazo");
    };
    assert_eq!(campos_mantidos, ["cargo"]);
    let donos: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT id, contato_id FROM oraculo_atendimento WHERE tenant_id = $1 ORDER BY id",
    )
    .bind(tenant.id)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        donos,
        vec![
            (conversa_a, ana),
            (conversa_b, ana2),
            (nova_a, ana),
            (nova_b, ana2)
        ]
    );
    let telefones: Vec<(i32, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT id, telefone, cargo FROM oraculo_contato WHERE tenant_id = $1 ORDER BY id",
    )
    .bind(tenant.id)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        telefones,
        vec![
            (ana, Some(a.into()), Some("Gerente".into())),
            (ana2, Some(b.into()), Some("Compradora".into()))
        ]
    );

    // Outra empresa usuária não vê, não junta e não desfaz.
    let uniao_id = juntar(&mut tx, &ctx, ana, ana2).await;
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F5a B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    let dela = contato(&mut tx, &ctx_b, a, "Ana Exemplo").await;
    assert!(uniao::prever(&mut tx, &ctx_b, dela, ana)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        uniao::juntar(&mut tx, &ctx_b, dela, ana, &Escolhas::new(), "x")
            .await
            .unwrap(),
        DesfechoUniao::NaoEncontrado
    );
    assert_eq!(
        uniao::desfazer(&mut tx, &ctx_b, uniao_id).await.unwrap(),
        DesfechoReversao::NaoEncontrada
    );
    assert!(!uniao::marcar_distintos(&mut tx, &ctx_b, dela, ana)
        .await
        .unwrap());
    assert!(uniao::listar(&mut tx, &ctx_b, 50).await.unwrap().is_empty());
    assert!(uniao::sugerir(&mut tx, &ctx_b, 50)
        .await
        .unwrap()
        .is_empty());

    tx.rollback().await.unwrap();
}

/// Só quem administra junta, desfaz e vê sugestões; editar cadastro não basta.
#[tokio::test]
async fn test_uniao_exige_administrador() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F5a Escopo").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let mut ctx = criar_contexto_teste(tenant.id);
    ctx.user_scopes = vec!["clientes:write".into()];
    assert!(uniao::prever(&mut tx, &ctx, 1, 2).await.is_err());
    assert!(uniao::juntar(&mut tx, &ctx, 1, 2, &Escolhas::new(), "x")
        .await
        .is_err());
    assert!(uniao::desfazer(&mut tx, &ctx, 1).await.is_err());
    assert!(uniao::listar(&mut tx, &ctx, 5).await.is_err());
    assert!(uniao::sugerir(&mut tx, &ctx, 5).await.is_err());
    assert!(uniao::marcar_distintos(&mut tx, &ctx, 1, 2).await.is_err());
    tx.rollback().await.unwrap();
}

/// Junções em cadeia, número que saiu, exclusão do principal e contato que só
/// tinha o identificador do WhatsApp.
#[tokio::test]
async fn test_quando_nao_da_para_desfazer() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F5a Recusas").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let um = contato(&mut tx, &ctx, "5511988880001", "Um").await;
    let dois = contato(&mut tx, &ctx, "5511977770002", "Dois").await;
    let tres = contato(&mut tx, &ctx, "5511966660003", "Três").await;

    // Um recebe Dois; Três recebe Um: a primeira só se desfaz depois da segunda.
    let primeira = juntar(&mut tx, &ctx, um, dois).await;
    let segunda = juntar(&mut tx, &ctx, tres, um).await;
    assert_eq!(
        contato_numeros::listar(&mut tx, &ctx, tres)
            .await
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        uniao::desfazer(&mut tx, &ctx, primeira).await.unwrap(),
        DesfechoReversao::HaMaisNova
    );
    let lista = uniao::listar(&mut tx, &ctx, 10).await.unwrap();
    assert_eq!(
        lista
            .iter()
            .map(|u| (u.id, u.pode_desfazer))
            .collect::<Vec<_>>(),
        vec![(segunda, true), (primeira, false)]
    );
    assert!(matches!(
        uniao::desfazer(&mut tx, &ctx, segunda).await.unwrap(),
        DesfechoReversao::Desfeita { .. }
    ));

    // O número que veio de Dois foi removido de Um.
    let veio = contato_numeros::listar(&mut tx, &ctx, um).await.unwrap()[1].id;
    contato_numeros::remover(&mut tx, &ctx, um, veio)
        .await
        .unwrap();
    assert_eq!(
        uniao::desfazer(&mut tx, &ctx, primeira).await.unwrap(),
        DesfechoReversao::NumeroSaiu
    );

    // Excluir o principal apaga as fotos na hora, inclusive as da cadeia.
    let terceira = juntar(&mut tx, &ctx, tres, um).await;
    exclusao::excluir(&mut tx, &ctx, TipoExcluivel::Contato, tres as i64, None)
        .await
        .unwrap();
    let com_foto: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM contato_uniao_item
          WHERE tenant_id = $1 AND (antes IS NOT NULL OR depois IS NOT NULL)",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(com_foto, 0);
    assert_eq!(
        uniao::desfazer(&mut tx, &ctx, terceira).await.unwrap(),
        DesfechoReversao::ForaDoPrazo
    );

    // Só o identificador do WhatsApp recebe quem tem telefone: o telefone passa
    // a ser o principal, e desfazer devolve os dois como eram.
    let lid = "82506422431828";
    let so_lid = conversa_da_mensagem(&mut tx, &ctx, lid, Some(lid), None)
        .await
        .unwrap()
        .contato_id;
    let quatro = contato(&mut tx, &ctx, "5511955550004", "Quatro").await;
    let antes = estado(&mut tx, &ctx).await;
    let uniao_id = juntar(&mut tx, &ctx, so_lid, quatro).await;
    let numeros = contato_numeros::listar(&mut tx, &ctx, so_lid)
        .await
        .unwrap();
    assert_eq!(numeros[0].telefone, "5511955550004");
    assert_eq!(
        (numeros[1].tipo.as_str(), numeros[1].principal),
        ("lid", false)
    );
    uniao::desfazer(&mut tx, &ctx, uniao_id).await.unwrap();
    assert_eq!(estado(&mut tx, &ctx).await, antes);

    tx.rollback().await.unwrap();
}

/// D13: o que é sugestão forte, o que é fraca e o que nunca é sugestão.
#[tokio::test]
async fn test_sugestoes_de_uniao() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F5a Sugestões").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let mut ids = Vec::new();
    for (i, nome) in [
        "Ângela Souza",
        "angela  souza",
        "Bruno Lima",
        "Bruno Lima",
        "Carla",
        "Carla Dias",
        "Recepção Um",
        "Financeiro",
        "Ana",
        "Ana",
        "",
        "",
    ]
    .into_iter()
    .enumerate()
    {
        ids.push(contato(&mut tx, &ctx, &format!("551198888{i:04}"), nome).await);
    }
    let empresa = criar_empresa(&mut tx, &ctx, "Empresa Um").await;
    for quem in [ids[0], ids[1]] {
        repo_cliente::vincular_contato(&mut tx, &ctx, empresa, quem, true)
            .await
            .unwrap();
    }
    for (quem, email) in [
        (ids[4], "carla@exemplo.com"),
        (ids[5], "CARLA@exemplo.com"),
        (ids[6], "geral@exemplo.com"),
        (ids[7], "geral@exemplo.com"),
    ] {
        contato_emails::adicionar(&mut tx, &ctx, quem, email, "trabalho", true)
            .await
            .unwrap();
    }

    let mut duplas: Vec<(i64, i64, bool, Vec<String>)> = uniao::sugerir(&mut tx, &ctx, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|s| {
            let id = |v: &serde_json::Value| v["id"].as_i64().unwrap();
            (id(&s.a), id(&s.b), s.forte, s.motivos)
        })
        .collect();
    duplas.sort();
    let id = |i: usize| ids[i] as i64;
    let m = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        duplas,
        vec![
            (
                id(0),
                id(1),
                true,
                m(&["mesmo_nome", "mesmo_nome_e_empresa"])
            ),
            (id(2), id(3), false, m(&["mesmo_nome"])),
            (id(4), id(5), true, m(&["mesmo_email"])),
            (id(6), id(7), false, m(&["mesmo_email_nome_diferente"])),
        ],
        "um nome só, ou nome vazio, não é sugestão"
    );

    assert!(uniao::marcar_distintos(&mut tx, &ctx, ids[3], ids[2])
        .await
        .unwrap());
    let restantes = uniao::sugerir(&mut tx, &ctx, 50).await.unwrap();
    assert_eq!(restantes.len(), 3);
    assert!(restantes.iter().all(|s| s.a["id"] != id(2)));
    assert!(restantes[0].forte && !restantes[2].forte, "fortes primeiro");

    tx.rollback().await.unwrap();
}

/// Mensagem que chega durante a junção espera e cai no contato que ficou; no
/// dia 31 a foto some e não se desfaz mais. Grava de verdade e apaga o tenant
/// no fim.
#[tokio::test]
async fn test_mensagem_durante_a_juncao_e_prazo() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F5a Corrida").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let ana = contato(&mut tx, &ctx, "5511988880001", "Ana").await;
    let ana2 = contato(&mut tx, &ctx, "5511977770002", "Ana Trabalho").await;
    tx.commit().await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let uniao_id = juntar(&mut tx, &ctx, ana, ana2).await;
    let chegada = {
        let (pool, ctx) = (pool.clone(), ctx.clone());
        tokio::spawn(async move {
            let mut tx = pool.begin().await.unwrap();
            configurar_tenant_transacao(&mut tx, ctx.tenant_id).await;
            let c = conversa_da_mensagem(&mut tx, &ctx, "551177770002", None, None)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            c.contato_id
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let esperou = !chegada.is_finished();
    tx.commit().await.unwrap();
    let dono = chegada.await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let contatos: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM oraculo_contato WHERE tenant_id = $1")
            .bind(tenant.id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    sqlx::query(
        "UPDATE contato_uniao SET criado_em = NOW() - INTERVAL '31 days' WHERE tenant_id = $1",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    let vencida = uniao::desfazer(&mut tx, &ctx, uniao_id).await.unwrap();
    tx.commit().await.unwrap();
    let apagadas = uniao::apagar_fotos_vencidas(&obter_admin_pool_teste().await)
        .await
        .unwrap();

    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let com_foto: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM contato_uniao_item
          WHERE tenant_id = $1 AND (antes IS NOT NULL OR depois IS NOT NULL)",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    for sql in [
        "DELETE FROM oraculo_atendimento WHERE tenant_id = $1",
        "DELETE FROM oraculo_contato WHERE tenant_id = $1",
        "DELETE FROM tenants_tenant WHERE id = $1",
    ] {
        sqlx::query(sql)
            .bind(tenant.id)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    assert!(esperou, "a mensagem espera a junção terminar");
    assert_eq!((dono, contatos), (ana, 2), "nenhum contato novo");
    assert_eq!(vencida, DesfechoReversao::ForaDoPrazo);
    assert!(apagadas >= 1);
    assert_eq!(com_foto, 0);
}

/// Achados da auditoria da F5: junção desfeita não liga dois contatos, o lote
/// de importação não leva o número que chegou por junção, número trocado depois
/// não volta, e o que a IA leu acompanha.
#[tokio::test]
async fn test_uniao_com_exclusao_importacao_e_ia() {
    use domain_contatos::{ItemDeAgenda, NumeroDeAgenda};
    use infrastructure_postgres::clientes::importacao::{
        self, DesfechoImportacao, FonteDoLote, PedidoDeImportacao,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F5a Auditoria").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // Dois saiu de Um e recebeu Três; excluir Um não mexe na junção de Dois.
    let um = contato(&mut tx, &ctx, "5511988880001", "Um").await;
    let dois = contato(&mut tx, &ctx, "5511977770002", "Dois").await;
    let tres = contato(&mut tx, &ctx, "5511966660003", "Três").await;
    let desfeita = juntar(&mut tx, &ctx, um, dois).await;
    uniao::desfazer(&mut tx, &ctx, desfeita).await.unwrap();
    let vigente = juntar(&mut tx, &ctx, dois, tres).await;
    exclusao::excluir(&mut tx, &ctx, TipoExcluivel::Contato, um as i64, None)
        .await
        .unwrap();
    let pode =
        |l: Vec<uniao::UniaoResumo>, id: i32| l.iter().any(|u| u.id == id && u.pode_desfazer);
    let lista = uniao::listar(&mut tx, &ctx, 10).await.unwrap();
    assert!(pode(lista, vigente));

    // Só quem saiu por junção vigente fica fora de "Excluídos"; a marca antiga
    // da migração 0066 não esconde ninguém.
    let antigo = contato(&mut tx, &ctx, "5511922220009", "Antigo").await;
    sqlx::query(
        "UPDATE oraculo_contato
            SET excluido_em = NOW(), metadados = jsonb_build_object('unido_a', $3::int)
          WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant.id)
    .bind(antigo)
    .bind(dois)
    .execute(&mut *tx)
    .await
    .unwrap();
    let excluidos: Vec<i64> =
        exclusao::listar_excluidos(&mut tx, &ctx, Some(TipoExcluivel::Contato), 50)
            .await
            .unwrap()
            .into_iter()
            .map(|i| i.id)
            .collect();
    assert!(excluidos.contains(&(um as i64)) && excluidos.contains(&(antigo as i64)));
    assert!(!excluidos.contains(&(tres as i64)));

    // O número que veio de Três foi trocado na própria linha: não volta.
    let veio = contato_numeros::listar(&mut tx, &ctx, dois).await.unwrap()[1].id;
    sqlx::query("UPDATE oraculo_contato_telefone SET telefone = '5511966660033' WHERE id = $1")
        .bind(veio)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        uniao::desfazer(&mut tx, &ctx, vigente).await.unwrap(),
        DesfechoReversao::NumeroSaiu
    );

    // Lote que cria um contato com dois números; ele é juntado a outro, e
    // desfazer o lote não pode levar o número que a junção trouxe.
    let quatro = contato(&mut tx, &ctx, "5511955550004", "Quatro").await;
    let itens = vec![ItemDeAgenda {
        nome: "Cinco".into(),
        numeros: [("5511944440005", true), ("5511944440006", false)]
            .into_iter()
            .map(|(t, preferido)| NumeroDeAgenda {
                telefone: t.to_string(),
                rotulo: "celular",
                preferido,
            })
            .collect(),
    }];
    let fonte = FonteDoLote::Arquivo {
        formato: "vcf".into(),
        conteudo_sha256: "d".repeat(64),
    };
    let feito = importacao::aplicar_itens(
        &mut tx,
        &ctx,
        &fonte,
        &itens,
        PedidoDeImportacao {
            simulacao: false,
            esperado: Some(1),
            teto: 100,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let DesfechoImportacao::Aplicado { importacao_id, .. } = feito else {
        panic!("devia aplicar: {feito:?}");
    };
    let cinco: i32 = sqlx::query_scalar(
        "SELECT id FROM oraculo_contato WHERE tenant_id = $1 AND telefone = '5511944440005'",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    for (quem, entidades) in [
        (quatro, serde_json::json!({"cidade": "Goiânia"})),
        (
            cinco,
            serde_json::json!({"cidade": "Anápolis", "time": "Vila"}),
        ),
    ] {
        sqlx::query(
            "UPDATE oraculo_contato SET metadados = jsonb_build_object('entidades', $2::jsonb)
              WHERE id = $1",
        )
        .bind(quem)
        .bind(entidades)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    let antes = estado(&mut tx, &ctx).await;
    let uniao_id = juntar(&mut tx, &ctx, quatro, cinco).await;
    let entidades: serde_json::Value =
        sqlx::query_scalar("SELECT metadados->'entidades' FROM oraculo_contato WHERE id = $1")
            .bind(quatro)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(
        entidades,
        serde_json::json!({"cidade": "Goiânia", "time": "Vila"})
    );
    importacao::desfazer(&mut tx, &ctx, importacao_id)
        .await
        .unwrap();
    assert_eq!(
        contato_numeros::listar(&mut tx, &ctx, quatro)
            .await
            .unwrap()
            .len(),
        3
    );
    assert!(matches!(
        uniao::desfazer(&mut tx, &ctx, uniao_id).await.unwrap(),
        DesfechoReversao::Desfeita { .. }
    ));
    assert_eq!(estado(&mut tx, &ctx).await, antes);

    tx.rollback().await.unwrap();
}
