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

async fn criar_empresa(tx: &mut Tx<'_>, ctx: &RequestContext, nome: &str) -> i32 {
    repo_cliente::criar_cliente(
        tx,
        ctx,
        &DadosCliente {
            nome_fantasia: nome.into(),
            tipo: Some("pj".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

/// F2 — a empresa principal: a primeira ligada, trocável, com promoção ao
/// desligar e ao excluir; aparece no quadro, na ficha e no destino do
/// encaminhamento; e nada atravessa de um tenant para outro.
#[tokio::test]
async fn test_empresa_principal_do_contato() {
    use infrastructure_postgres::atendimentos::atendimentos as repo_atend;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F2 Empresa").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let ana = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511988880001", Some("Ana"))
        .await
        .unwrap()
        .id;
    let atendimento: i32 = sqlx::query_scalar(
        "INSERT INTO oraculo_atendimento (tenant_id, contato_id, status, data_inicio)
         VALUES ($1, $2, 'fila', NOW()) RETURNING id",
    )
    .bind(tenant.id)
    .bind(ana)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    // A de menor id é ligada por último: quem manda é a ordem do vínculo.
    let a = criar_empresa(&mut tx, &ctx, "Empresa A").await;
    let b = criar_empresa(&mut tx, &ctx, "Gráfica B").await;
    for empresa in [b, a] {
        assert!(
            repo_cliente::vincular_contato(&mut tx, &ctx, empresa, ana, true)
                .await
                .unwrap()
        );
    }

    // Repetir o vínculo não muda nada.
    repo_cliente::vincular_contato(&mut tx, &ctx, a, ana, true)
        .await
        .unwrap();
    let lista = repo_cliente::empresas_do_contato(&mut tx, &ctx, ana)
        .await
        .unwrap();
    let resumo: Vec<(i32, bool)> = lista.iter().map(|e| (e.cliente_id, e.principal)).collect();
    assert_eq!(resumo, vec![(b, true), (a, false)]);

    async fn no_card(tx: &mut Tx<'_>, ctx: &RequestContext, atendimento: i32) -> String {
        repo_atend::contatos_do_quadro(tx, ctx, &[atendimento])
            .await
            .unwrap()
            .remove(0)
            .empresa
    }
    assert_eq!(no_card(&mut tx, &ctx, atendimento).await, "Gráfica B");

    assert!(
        repo_cliente::definir_empresa_principal(&mut tx, &ctx, ana, a)
            .await
            .unwrap()
    );
    assert_eq!(no_card(&mut tx, &ctx, atendimento).await, "Empresa A");
    let ficha = repo_atend::contato_do_atendimento(&mut tx, &ctx, atendimento)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ficha.empresas[0]["cliente_id"], a);
    assert_eq!(ficha.empresas[1]["cliente_id"], b);

    // O CEP lido pela IA vai para a principal, não para a de menor id.
    repo_cliente::definir_empresa_principal(&mut tx, &ctx, ana, b)
        .await
        .unwrap();
    assert_eq!(
        repo_cliente::preencher_cep_vazio(&mut tx, &ctx, atendimento, "01001000")
            .await
            .unwrap(),
        Some(b)
    );

    // A busca do quadro acha pela empresa, sem depender de acento.
    let filtro = repo_atend::FiltroDoQuadro {
        busca: "grafica b".into(),
        ..Default::default()
    };
    let achados = repo_atend::listar_ativos_do_tenant(&mut tx, &ctx, None, &filtro, 10)
        .await
        .unwrap();
    assert_eq!(achados.len(), 1);

    // Empresa principal excluída some do cartão, e a próxima aparece.
    let excluir = |id: i32| {
        sqlx::query(
            "UPDATE oraculo_cliente SET excluido_em = NOW() WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant.id)
        .bind(id)
    };
    excluir(b).execute(&mut *tx).await.unwrap();
    assert_eq!(no_card(&mut tx, &ctx, atendimento).await, "Empresa A");
    // Não dá para promover empresa excluída.
    assert!(
        !repo_cliente::definir_empresa_principal(&mut tx, &ctx, ana, b)
            .await
            .unwrap()
    );
    // O próximo vínculo tira a marca da excluída.
    let c = criar_empresa(&mut tx, &ctx, "Empresa C").await;
    repo_cliente::vincular_contato(&mut tx, &ctx, c, ana, true)
        .await
        .unwrap();
    // Desligar a principal promove a mais antiga das que restam.
    repo_cliente::vincular_contato(&mut tx, &ctx, a, ana, false)
        .await
        .unwrap();
    let lista = repo_cliente::empresas_do_contato(&mut tx, &ctx, ana)
        .await
        .unwrap();
    let resumo: Vec<(i32, bool)> = lista.iter().map(|e| (e.cliente_id, e.principal)).collect();
    assert_eq!(resumo, vec![(c, true)]);
    let vinculados = repo_cliente::contatos_do_cliente(&mut tx, &ctx, c)
        .await
        .unwrap();
    assert_eq!(vinculados.len(), 1);

    // Isolamento: outro tenant não lista, não liga e não promove.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F2 Empresa B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    let empresa_b = criar_empresa(&mut tx, &ctx_b, "Empresa do B").await;
    assert!(repo_cliente::empresas_do_contato(&mut tx, &ctx_b, ana)
        .await
        .unwrap()
        .is_empty());
    assert!(
        !repo_cliente::vincular_contato(&mut tx, &ctx_b, empresa_b, ana, true)
            .await
            .unwrap()
    );
    assert!(
        !repo_cliente::definir_empresa_principal(&mut tx, &ctx_b, ana, c)
            .await
            .unwrap()
    );

    tx.rollback().await.unwrap();
}

/// Os números vivos do contato: `(telefone, principal)`, o principal primeiro.
async fn numeros(tx: &mut Tx<'_>, ctx: &RequestContext, contato: i32) -> Vec<(String, bool)> {
    sqlx::query_as(
        "SELECT telefone, principal FROM oraculo_contato_telefone
          WHERE tenant_id = $1 AND contato_id = $2 AND excluido_em IS NULL
          ORDER BY principal DESC, id",
    )
    .bind(ctx.tenant_id)
    .bind(contato)
    .fetch_all(&mut **tx)
    .await
    .unwrap()
}

/// F3a — o gatilho mantém `telefone` e a tabela de números iguais nos dois
/// sentidos; o banco recusa o mesmo celular em dois contatos; a conversa nasce
/// com o número e não muda quando o principal muda.
#[tokio::test]
async fn test_espelho_dos_numeros_do_contato() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F3a").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let s = |t: &str, p: bool| (t.to_string(), p);

    let ana = repo
        .salvar(&mut tx, &ctx, "5511988880001", Some("Ana"))
        .await
        .unwrap()
        .id;
    assert_eq!(
        numeros(&mut tx, &ctx, ana).await,
        vec![s("5511988880001", true)]
    );
    let conversa: i32 = sqlx::query_scalar(
        "INSERT INTO oraculo_atendimento (tenant_id, contato_id) VALUES ($1, $2) RETURNING id",
    )
    .bind(tenant.id)
    .bind(ana)
    .fetch_one(&mut *tx)
    .await
    .unwrap();

    // Um segundo número, que vira o principal pela tabela.
    let segundo: i32 = sqlx::query_scalar(
        "INSERT INTO oraculo_contato_telefone (tenant_id, contato_id, telefone)
         VALUES ($1, $2, '5511977770002') RETURNING id",
    )
    .bind(tenant.id)
    .bind(ana)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    for sql in [
        "UPDATE oraculo_contato_telefone SET principal = FALSE WHERE contato_id = $1 AND id <> $2",
        "UPDATE oraculo_contato_telefone SET principal = TRUE WHERE contato_id = $1 AND id = $2",
    ] {
        sqlx::query(sql)
            .bind(ana)
            .bind(segundo)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    let telefones: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT c.telefone, a.telefone_conversa
           FROM oraculo_atendimento a JOIN oraculo_contato c ON c.id = a.contato_id
          WHERE a.tenant_id = $1 AND a.id = $2",
    )
    .bind(tenant.id)
    .bind(conversa)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        telefones,
        (Some("5511977770002".into()), Some("5511988880001".into())),
        "o espelho acompanha o principal; a conversa, não"
    );

    // Sem principal, o espelho fica nulo: o número removido não leva a ninguém.
    sqlx::query("SAVEPOINT sem_principal")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("DELETE FROM oraculo_contato_telefone WHERE id = $1")
        .bind(segundo)
        .execute(&mut *tx)
        .await
        .unwrap();
    let espelhado: Option<String> =
        sqlx::query_scalar("SELECT telefone FROM oraculo_contato WHERE id = $1")
            .bind(ana)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(espelhado, None);
    sqlx::query("ROLLBACK TO SAVEPOINT sem_principal")
        .execute(&mut *tx)
        .await
        .unwrap();

    // Pela coluna, para um número que a pessoa já tem: só troca o principal.
    sqlx::query("UPDATE oraculo_contato SET telefone = '551188880001' WHERE id = $1")
        .bind(ana)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        numeros(&mut tx, &ctx, ana).await,
        vec![s("551188880001", true), s("5511977770002", false)]
    );
    // Para um número novo: o principal é trocado, o outro fica.
    sqlx::query("UPDATE oraculo_contato SET telefone = '5511966660003' WHERE id = $1")
        .bind(ana)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        numeros(&mut tx, &ctx, ana).await,
        vec![s("5511966660003", true), s("5511977770002", false)]
    );

    // O número secundário de Ana, sem o nono dígito, não entra em outro contato.
    sqlx::query("SAVEPOINT repetido")
        .execute(&mut *tx)
        .await
        .unwrap();
    let erro = sqlx::query(
        "INSERT INTO oraculo_contato (tenant_id, telefone) VALUES ($1, '551177770002')",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        erro.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23505")
    );
    sqlx::query("ROLLBACK TO SAVEPOINT repetido")
        .execute(&mut *tx)
        .await
        .unwrap();

    // Outro tenant pode ter o mesmo número, e não enxerga os da Ana.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F3a B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    let vistos: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM oraculo_contato_telefone WHERE contato_id = $1")
            .bind(ana)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(vistos, 0, "RLS");
    repo.salvar(&mut tx, &ctx_b, "5511977770002", None)
        .await
        .unwrap();
    configurar_tenant_transacao(&mut tx, tenant.id).await;

    // Excluir o contato libera os números: quem volta a escrever é contato novo.
    sqlx::query("UPDATE oraculo_contato SET excluido_em = NOW() WHERE id = $1")
        .bind(ana)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(numeros(&mut tx, &ctx, ana).await.is_empty());
    let nova = repo
        .salvar(&mut tx, &ctx, "5511966660003", None)
        .await
        .unwrap()
        .id;
    assert_ne!(nova, ana);

    tx.rollback().await.unwrap();
}
