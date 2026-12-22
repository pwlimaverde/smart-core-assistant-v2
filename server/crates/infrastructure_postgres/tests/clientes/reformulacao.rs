//! Plano 47 (reformulação dos contatos), contra o banco real.
//!
//! Dados sintéticos; tudo dentro de uma transação desfeita no fim.

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::clientes::clientes::{self as repo_cliente, DadosCliente};
use infrastructure_postgres::clientes::contato_emails::{self, DesfechoEmail, EdicaoEmail};
use infrastructure_postgres::clientes::contatos::{
    ia_em_lote, listar_pagina, obter_da_lista, ContatoRepository, DesfechoIaLote, EdicaoContato,
    PostgresContatoRepository,
};
use infrastructure_postgres::RequestContext;
use sqlx::{Postgres, Transaction};

type Tx<'a> = Transaction<'a, Postgres>;

/// O espelho (`oraculo_contato.email`) e a marca da IA.
async fn espelho(tx: &mut Tx<'_>, ctx: &RequestContext, id: i32) -> (Option<String>, Vec<String>) {
    sqlx::query_as(
        "SELECT email, campos_pela_ia FROM oraculo_contato WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .unwrap()
}

/// F1 — 450 contatos por páginas: todos aparecem, nenhum se perde quando um
/// deles recebe mensagem no meio da rolagem, e a contagem do lote de IA bate
/// com o total da lista.
#[tokio::test]
async fn test_lista_paginada_nao_perde_quem_se_mexe() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F1 Páginas").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // De três em três com a mesma última interação: o desempate é o id.
    sqlx::query(
        "INSERT INTO oraculo_contato (tenant_id, telefone, nome_contato, ultima_interacao)
         SELECT $1, '55119' || lpad(n::text, 8, '0'), 'Pessoa ' || n,
                NOW() - INTERVAL '1 day' - ((n / 3) || ' minutes')::interval
           FROM generate_series(1, 450) n",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap();

    let p1 = listar_pagina(&mut tx, &ctx, None, 200, None).await.unwrap();
    assert_eq!((p1.itens.len(), p1.total), (200, 450));
    let c1 = p1.proximo.expect("há mais páginas");

    // Alguém da última página ainda não mostrada recebe mensagem agora.
    let mexido: i32 = sqlx::query_scalar(
        "UPDATE oraculo_contato SET ultima_interacao = NOW()
          WHERE id = (SELECT id FROM oraculo_contato WHERE tenant_id = $1
                       ORDER BY ultima_interacao, id LIMIT 1)
      RETURNING id",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();

    let p2 = listar_pagina(&mut tx, &ctx, None, 200, Some(&c1))
        .await
        .unwrap();
    let c2 = p2.proximo.expect("há uma terceira página");
    let p3 = listar_pagina(&mut tx, &ctx, None, 200, Some(&c2))
        .await
        .unwrap();
    assert!(p3.proximo.is_none(), "acabou");

    let mut ids: Vec<i32> = [&p1, &p2, &p3]
        .iter()
        .flat_map(|p| p.itens.iter().map(|c| c.id))
        .collect();
    let recebidos = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 450, "todos aparecem");
    assert_eq!(recebidos, 450, "sem repetir");
    assert!(p3.itens.iter().any(|c| c.id == mexido), "quem se mexeu");

    let lote = ia_em_lote(&mut tx, &ctx, None, true, true, None, 5_000)
        .await
        .unwrap();
    assert!(matches!(lote, DesfechoIaLote::Simulado(c) if c.total_no_filtro == p1.total));

    tx.rollback().await.unwrap();
}

/// F1 — a busca acha pela empresa, por qualquer e-mail e pelo telefone com
/// máscara, com ou sem DDI e com ou sem o nono dígito, sem depender de acento.
#[tokio::test]
async fn test_busca_de_contatos() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F1 Busca").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let ana = repo
        .salvar(&mut tx, &ctx, "5511988880001", Some("Ângela Exemplo"))
        .await
        .unwrap()
        .id;
    let outro = repo
        .salvar(&mut tx, &ctx, "5521977770002", Some("Outro"))
        .await
        .unwrap()
        .id;
    let empresa = repo_cliente::criar_cliente(
        &mut tx,
        &ctx,
        &DadosCliente {
            nome_fantasia: "Gráfica Exemplo".into(),
            tipo: Some("pj".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    repo_cliente::vincular_contato(&mut tx, &ctx, empresa, ana, true)
        .await
        .unwrap();
    for (email, principal) in [("ang@exemplo.com", true), ("compras@grafica.com", false)] {
        contato_emails::adicionar(&mut tx, &ctx, ana, email, "trabalho", principal)
            .await
            .unwrap();
    }

    for busca in [
        "(11) 98888-0001",
        "11988880001",
        "551188880001",
        "+55 11 98888-0001",
        "angela",
        "GRAFICA ex",
        "compras@",
        "ANG@exemplo",
    ] {
        let p = listar_pagina(&mut tx, &ctx, Some(busca), 50, None)
            .await
            .unwrap();
        let ids: Vec<i32> = p.itens.iter().map(|c| c.id).collect();
        assert_eq!((ids, p.total), (vec![ana], 1), "busca: {busca}");
    }
    let nada = listar_pagina(&mut tx, &ctx, Some("50%"), 50, None)
        .await
        .unwrap();
    assert!(nada.itens.is_empty(), "o % é texto, não curinga");

    // Um contato só, para a edição: os mesmos campos da lista.
    let um = obter_da_lista(&mut tx, &ctx, ana).await.unwrap().unwrap();
    assert_eq!((um.id, um.emails.as_array().map(Vec::len)), (ana, Some(2)));

    // Empresa excluída não acha mais ninguém.
    sqlx::query("UPDATE oraculo_cliente SET excluido_em = NOW() WHERE tenant_id = $1 AND id = $2")
        .bind(tenant.id)
        .bind(empresa)
        .execute(&mut *tx)
        .await
        .unwrap();
    let p = listar_pagina(&mut tx, &ctx, Some("grafica exemplo"), 50, None)
        .await
        .unwrap();
    assert!(p.itens.is_empty());

    // Isolamento: outro tenant, com a mesma busca, não vê nada.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F1 Busca B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    let p = listar_pagina(&mut tx, &ctx_b, Some("angela"), 50, None)
        .await
        .unwrap();
    assert_eq!((p.itens.len(), p.total), (0, 0));
    assert!(obter_da_lista(&mut tx, &ctx_b, ana)
        .await
        .unwrap()
        .is_none());
    assert!(outro > 0);

    tx.rollback().await.unwrap();
}

/// F1 — e-mails: espelho do principal nos dois sentidos, promoção ao remover,
/// repetido e teto recusados, IA nunca toma o lugar do principal, e nada
/// atravessa de um tenant para outro.
#[tokio::test]
async fn test_emails_do_contato() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F1 E-mails").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let id = repo
        .criar_manual(
            &mut tx,
            &ctx,
            "5511988880001",
            Some("Ana"),
            Some("a@exemplo.com"),
        )
        .await
        .unwrap()
        .id;

    // O e-mail da coluna virou o principal da tabela.
    let lista = contato_emails::listar(&mut tx, &ctx, id).await.unwrap();
    assert_eq!(lista.len(), 1);
    assert!(lista[0].principal && lista[0].email == "a@exemplo.com");
    let primeiro = lista[0].id;

    // Segundo e-mail: o principal não muda até alguém pedir.
    let DesfechoEmail::Feito { email_id: segundo } =
        contato_emails::adicionar(&mut tx, &ctx, id, "b@exemplo.com", "pessoal", false)
            .await
            .unwrap()
    else {
        panic!("o segundo e-mail entra");
    };
    assert_eq!(
        espelho(&mut tx, &ctx, id).await.0.as_deref(),
        Some("a@exemplo.com")
    );
    assert_eq!(
        contato_emails::adicionar(&mut tx, &ctx, id, "A@Exemplo.com", "outro", false)
            .await
            .unwrap(),
        DesfechoEmail::Repetido
    );
    let promover = EdicaoEmail {
        principal: true,
        ..Default::default()
    };
    contato_emails::atualizar(&mut tx, &ctx, id, segundo, &promover)
        .await
        .unwrap();
    assert_eq!(
        espelho(&mut tx, &ctx, id).await.0.as_deref(),
        Some("b@exemplo.com")
    );

    // A IA leu outro endereço: entra como secundário, marcado.
    assert!(
        contato_emails::acrescentar_pela_ia(&mut tx, &ctx, id, "ia@exemplo.com")
            .await
            .unwrap()
    );
    assert!(
        !contato_emails::acrescentar_pela_ia(&mut tx, &ctx, id, "IA@exemplo.com")
            .await
            .unwrap()
    );
    let lista = contato_emails::listar(&mut tx, &ctx, id).await.unwrap();
    let ia = lista.iter().find(|e| e.pela_ia).unwrap();
    assert!(!ia.principal);

    // Remover o principal promove o mais antigo dos que ficaram.
    contato_emails::remover(&mut tx, &ctx, id, segundo)
        .await
        .unwrap();
    let lista = contato_emails::listar(&mut tx, &ctx, id).await.unwrap();
    assert_eq!(lista[0].id, primeiro);
    assert!(lista[0].principal);

    // Porta antiga (edição): trocar pela coluna troca o principal; em branco
    // remove o principal e promove o próximo.
    let edicao = |email: &str| EdicaoContato {
        email: Some(email.into()),
        ..Default::default()
    };
    repo.atualizar(&mut tx, &ctx, id, edicao("novo@exemplo.com"))
        .await
        .unwrap();
    let lista = contato_emails::listar(&mut tx, &ctx, id).await.unwrap();
    assert_eq!(lista[0].email, "novo@exemplo.com");
    assert_eq!(lista.len(), 2);
    repo.atualizar(&mut tx, &ctx, id, edicao("")).await.unwrap();
    let (email, marcas) = espelho(&mut tx, &ctx, id).await;
    assert_eq!(email.as_deref(), Some("ia@exemplo.com"));
    assert_eq!(marcas, vec!["email".to_string()], "a marca acompanha");

    // Teto.
    for n in 0..9 {
        let e = format!("n{n}@exemplo.com");
        assert!(matches!(
            contato_emails::adicionar(&mut tx, &ctx, id, &e, "outro", false)
                .await
                .unwrap(),
            DesfechoEmail::Feito { .. }
        ));
    }
    assert_eq!(
        contato_emails::adicionar(&mut tx, &ctx, id, "onze@exemplo.com", "outro", false)
            .await
            .unwrap(),
        DesfechoEmail::AcimaDoTeto
    );

    // Isolamento: outro tenant não lê, não altera, não remove.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F1 E-mails B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert!(contato_emails::listar(&mut tx, &ctx_b, id)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        contato_emails::adicionar(&mut tx, &ctx_b, id, "x@exemplo.com", "outro", true)
            .await
            .unwrap(),
        DesfechoEmail::NaoEncontrado
    );
    assert_eq!(
        contato_emails::remover(&mut tx, &ctx_b, id, primeiro)
            .await
            .unwrap(),
        DesfechoEmail::NaoEncontrado
    );

    tx.rollback().await.unwrap();
}
