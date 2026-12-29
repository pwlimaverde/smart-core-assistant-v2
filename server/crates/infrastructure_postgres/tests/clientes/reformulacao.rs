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

pub(super) async fn criar_empresa(tx: &mut Tx<'_>, ctx: &RequestContext, nome: &str) -> i32 {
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

/// Uma conexão ativa, com o número `jid` tendo escrito por ela.
pub(super) async fn conexao_de(
    tx: &mut Tx<'_>,
    ctx: &RequestContext,
    jid: &str,
    contato: i32,
) -> i32 {
    let instancia: i32 = sqlx::query_scalar(
        "INSERT INTO whatsapp_instance (tenant_id, name, api_key, provider, connection_state)
         VALUES ($1, $2, '{}'::jsonb, 'evolution', 'connected') RETURNING id",
    )
    .bind(ctx.tenant_id)
    .bind(format!("f3b-{}", uuid::Uuid::new_v4()))
    .fetch_one(&mut **tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO whatsapp_contact (tenant_id, instance_id, jid, contact_id)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(ctx.tenant_id)
    .bind(instancia)
    .bind(jid)
    .bind(contato)
    .execute(&mut **tx)
    .await
    .unwrap();
    instancia
}

async fn acrescentar_numero(tx: &mut Tx<'_>, ctx: &RequestContext, contato: i32, telefone: &str) {
    sqlx::query(
        "INSERT INTO oraculo_contato_telefone (tenant_id, contato_id, telefone)
         VALUES ($1, $2, $3)",
    )
    .bind(ctx.tenant_id)
    .bind(contato)
    .bind(telefone)
    .execute(&mut **tx)
    .await
    .unwrap();
}

/// F3b — dois números em duas conexões: cada conversa responde pelo seu número
/// e pela sua conexão, a mensagem do segundo número não cria contato, e trocar
/// o principal não muda o destino do que já existe.
#[tokio::test]
async fn test_cada_conversa_responde_pelo_seu_numero() {
    use infrastructure_postgres::atendimentos::atendimentos::{
        buscar_ativo_por_telefone, conversa_da_mensagem,
    };
    use infrastructure_postgres::atendimentos::mensagens::{
        resolver_destino_do_atendimento, MensagemRepository, NovaMensagem,
        PostgresMensagemRepository,
    };
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F3b").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let (a, b) = ("5511988880001", "5511977770002");

    let ana = repo.salvar(&mut tx, &ctx, a, Some("Ana")).await.unwrap().id;
    acrescentar_numero(&mut tx, &ctx, ana, b).await;
    let con_a = conexao_de(&mut tx, &ctx, a, ana).await;
    let con_b = conexao_de(&mut tx, &ctx, b, ana).await;

    let de_a = conversa_da_mensagem(&mut tx, &ctx, a, None, Some("Ana"))
        .await
        .unwrap();
    // Sem o nono dígito, é o mesmo número B.
    let de_b = conversa_da_mensagem(&mut tx, &ctx, "551177770002", None, Some("Ana Trabalho"))
        .await
        .unwrap();
    assert_eq!((de_a.contato_id, de_b.contato_id), (ana, ana));
    assert!(de_a.nova && de_b.nova);
    assert_ne!(de_a.atendimento.id, de_b.atendimento.id);
    let de_novo = conversa_da_mensagem(&mut tx, &ctx, b, None, None)
        .await
        .unwrap();
    assert!(!de_novo.nova);
    assert_eq!(de_novo.atendimento.id, de_b.atendimento.id);

    // O nome que veio pelo número secundário não renomeia o contato.
    let perfis: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT c.nome_perfil_whatsapp, t.nome_perfil
           FROM oraculo_contato c
           JOIN oraculo_contato_telefone t ON t.contato_id = c.id AND t.telefone = $2
          WHERE c.id = $1",
    )
    .bind(ana)
    .bind(b)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(perfis, (Some("Ana".into()), Some("Ana Trabalho".into())));

    let destino = |id: i32, con: i32, tel: &str| (id, Some((con as i64, tel.to_string())));
    for troca_principal in [false, true] {
        if troca_principal {
            sqlx::query("UPDATE oraculo_contato SET telefone = $2 WHERE id = $1")
                .bind(ana)
                .bind(b)
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        for (id, esperado) in [
            destino(de_a.atendimento.id, con_a, a),
            destino(de_b.atendimento.id, con_b, b),
        ] {
            assert_eq!(
                resolver_destino_do_atendimento(&mut tx, &ctx, id)
                    .await
                    .unwrap(),
                esperado
            );
            let msg = PostgresMensagemRepository
                .criar(&mut tx, &ctx, NovaMensagem::nova(id, "texto", "Oi", "bot"))
                .await
                .unwrap();
            let envio = PostgresMensagemRepository
                .resolver_destino_envio_outbound(&mut tx, &ctx, msg.id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(Some((envio.instance_id as i64, envio.to_number)), esperado);
        }
        // "Digitando": a conversa daquele número.
        assert_eq!(
            buscar_ativo_por_telefone(&mut tx, &ctx, b).await.unwrap(),
            Some(de_b.atendimento.id)
        );
    }

    // Ignorar B não ignora A, e o contato não ganha o selo de "todos".
    sqlx::query(
        "INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number) VALUES ($1, 'B', $2)",
    )
    .bind(tenant.id)
    .bind(b)
    .execute(&mut *tx)
    .await
    .unwrap();
    let linha = obter_da_lista(&mut tx, &ctx, ana).await.unwrap().unwrap();
    assert!(!linha.na_lista_branca);
    let marcas: Vec<(String, bool)> = linha
        .numeros
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (
                n["telefone"].as_str().unwrap().to_string(),
                n["na_lista_branca"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(marcas, vec![(b.to_string(), true), (a.to_string(), false)]);

    // Outro tenant com o mesmo número não alcança o contato nem a conversa.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F3b B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert_eq!(
        buscar_ativo_por_telefone(&mut tx, &ctx_b, b).await.unwrap(),
        None
    );
    let outro = conversa_da_mensagem(&mut tx, &ctx_b, b, None, None)
        .await
        .unwrap();
    assert_ne!(outro.contato_id, ana);

    tx.rollback().await.unwrap();
}

/// F3b — duas mensagens simultâneas do mesmo número, uma em cada forma do
/// celular: um contato e uma conversa. Grava de verdade (duas transações) e
/// apaga o tenant no fim.
#[tokio::test]
async fn test_mensagens_simultaneas_abrem_uma_conversa() {
    use infrastructure_postgres::atendimentos::atendimentos::conversa_da_mensagem;
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F3b Corrida").await;
    tx.commit().await.unwrap();
    let ctx = criar_contexto_teste(tenant.id);

    let chegada = |telefone: &'static str| {
        let (pool, ctx) = (pool.clone(), ctx.clone());
        tokio::spawn(async move {
            let mut tx = pool.begin().await.unwrap();
            configurar_tenant_transacao(&mut tx, ctx.tenant_id).await;
            let c = conversa_da_mensagem(&mut tx, &ctx, telefone, None, None)
                .await
                .unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            tx.commit().await.unwrap();
            (c.contato_id, c.atendimento.id, c.nova)
        })
    };
    let (um, dois) = tokio::join!(chegada("5511988880009"), chegada("551188880009"));
    let (um, dois) = (um.unwrap(), dois.unwrap());

    let mut tx = pool.begin().await.unwrap();
    configurar_tenant_transacao(&mut tx, tenant.id).await;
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

    assert_eq!((um.0, um.1), (dois.0, dois.1));
    assert!(um.2 != dois.2, "só uma das duas abre a conversa");
}

/// F3c — LID: o par guardado leva a mensagem que só traz o LID ao contato
/// certo; sem par, a conversa nasce marcada como `lid`, e a segunda mensagem
/// cai na mesma.
#[tokio::test]
async fn test_mensagem_so_com_lid() {
    use infrastructure_postgres::atendimentos::atendimentos::{
        buscar_ativo_por_telefone, conversa_da_mensagem,
    };
    use infrastructure_postgres::clientes::contato_numeros::telefone_do_lid;
    use infrastructure_postgres::integracoes::whatsapp::registrar_lid;
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F3c").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let (tel, lid) = ("5511988880001", "82506422431828");

    let ana = repo
        .salvar(&mut tx, &ctx, tel, Some("Ana"))
        .await
        .unwrap()
        .id;
    let con = conexao_de(&mut tx, &ctx, tel, ana).await;
    let pelo_telefone = conversa_da_mensagem(&mut tx, &ctx, tel, Some(lid), None)
        .await
        .unwrap();
    registrar_lid(&mut tx, &ctx, con, tel, lid).await.unwrap();

    let pelo_lid = conversa_da_mensagem(&mut tx, &ctx, lid, Some(lid), None)
        .await
        .unwrap();
    assert_eq!(pelo_lid.contato_id, ana);
    assert_eq!(pelo_lid.atendimento.id, pelo_telefone.atendimento.id);
    assert_eq!(pelo_lid.telefone, tel);
    assert_eq!(pelo_lid.destino, tel, "o bot responde ao telefone");
    assert_eq!(
        buscar_ativo_por_telefone(&mut tx, &ctx, lid).await.unwrap(),
        Some(pelo_telefone.atendimento.id),
        "a presença também pode trazer só o LID"
    );

    // LID desconhecido: conversa nova, marcada; nada se perde.
    let outro = "82506422439999";
    let nova = conversa_da_mensagem(&mut tx, &ctx, outro, Some(outro), None)
        .await
        .unwrap();
    assert!(nova.nova && nova.contato_id != ana);
    let de_novo = conversa_da_mensagem(&mut tx, &ctx, outro, Some(outro), None)
        .await
        .unwrap();
    assert_eq!(de_novo.atendimento.id, nova.atendimento.id);
    let tipo: String =
        sqlx::query_scalar("SELECT tipo FROM oraculo_contato_telefone WHERE contato_id = $1")
            .bind(nova.contato_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(tipo, "lid");
    // Sem telefone conhecido, responde ao LID com o sufixo: só os dígitos
    // seriam o telefone de outra pessoa.
    assert_eq!(nova.destino, format!("{outro}@lid"));
    let destino = infrastructure_postgres::atendimentos::mensagens::resolver_destino_do_atendimento;
    registrar_lid(&mut tx, &ctx, con, outro, outro)
        .await
        .unwrap();
    assert_eq!(
        destino(&mut tx, &ctx, nova.atendimento.id).await.unwrap(),
        Some((con as i64, format!("{outro}@lid")))
    );
    assert_eq!(
        destino(&mut tx, &ctx, pelo_telefone.atendimento.id)
            .await
            .unwrap(),
        Some((con as i64, tel.to_string()))
    );

    // Número ignorado que nunca virou contato: o par é guardado assim mesmo, e a
    // próxima mensagem, só com o LID, é reconhecida.
    let (ignorado, lid_ignorado) = ("5511988880777", "82506422437777");
    registrar_lid(&mut tx, &ctx, con, ignorado, lid_ignorado)
        .await
        .unwrap();
    assert_eq!(
        telefone_do_lid(&mut tx, &ctx, lid_ignorado).await.unwrap(),
        Some(ignorado.to_string())
    );

    // O par é do tenant.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F3c B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert_eq!(telefone_do_lid(&mut tx, &ctx_b, lid).await.unwrap(), None);

    tx.rollback().await.unwrap();
}

/// O LID de alguém conhecido não vira um segundo contato, por nenhuma entrada;
/// número estrangeiro de 14 ou 15 dígitos continua entrando.
#[tokio::test]
async fn test_lid_conhecido_nao_vira_contato() {
    use domain_contatos::ItemDeAgenda;
    use domain_whatsapp::telefone::ErroTelefone;
    use infrastructure_postgres::atendimentos::atendimentos::conversa_da_mensagem;
    use infrastructure_postgres::clientes::contato_numeros::{adicionar, DesfechoNumero};
    use infrastructure_postgres::clientes::importacao::{
        aplicar_itens, DesfechoImportacao, FonteDoLote, PedidoDeImportacao, TETO_ALTERACOES,
    };
    use infrastructure_postgres::integracoes::whatsapp::registrar_lid;
    use infrastructure_postgres::DbError;
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant LID").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let (tel, lid, estrangeiro) = ("5511988880001", "100000000000001", "490000000000002");

    let ana = repo
        .salvar(&mut tx, &ctx, tel, Some("Ana"))
        .await
        .unwrap()
        .id;
    let con = conexao_de(&mut tx, &ctx, tel, ana).await;
    registrar_lid(&mut tx, &ctx, con, tel, lid).await.unwrap();

    // Mensagem com o LID no lugar do telefone, sem a marca do provedor.
    let pelo_lid = conversa_da_mensagem(&mut tx, &ctx, lid, None, None)
        .await
        .unwrap();
    assert_eq!(pelo_lid.contato_id, ana);
    assert_eq!(pelo_lid.telefone, tel);
    assert_eq!(pelo_lid.destino, tel);
    let salvo = repo.salvar(&mut tx, &ctx, lid, None).await.unwrap();
    assert_eq!(salvo.id, ana);

    // À mão: recusado, com o motivo certo.
    let recusado = |e: DbError| matches!(e, DbError::TelefoneInvalido(ErroTelefone::Lid));
    let r = repo.criar_manual(&mut tx, &ctx, lid, None, None).await;
    assert!(recusado(r.unwrap_err()));
    let r = adicionar(&mut tx, &ctx, ana, lid, "celular", false).await;
    assert!(recusado(r.unwrap_err()));
    let r = repo
        .atualizar(
            &mut tx,
            &ctx,
            ana,
            EdicaoContato {
                telefone: Some(lid.into()),
                ..Default::default()
            },
        )
        .await;
    assert!(recusado(r.unwrap_err()));

    // Planilha com o LID na coluna do telefone: fora, e contado.
    let itens = [
        ItemDeAgenda::de_um_numero(lid.into(), "Ana Planilha".into()),
        ItemDeAgenda::de_um_numero("5511988880009".into(), "Bia".into()),
    ];
    let fonte = FonteDoLote::Arquivo {
        formato: "csv".into(),
        conteudo_sha256: "0".repeat(64),
    };
    let simulado = aplicar_itens(
        &mut tx,
        &ctx,
        &fonte,
        &itens,
        PedidoDeImportacao {
            simulacao: true,
            teto: TETO_ALTERACOES,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let DesfechoImportacao::Simulado(c) = simulado else {
        panic!("era só a simulação: {simulado:?}")
    };
    assert_eq!((c.novos, c.sem_telefone), (1, 1));

    // O tamanho não decide: estrangeiro longo entra pela mensagem e à mão.
    let fora = conversa_da_mensagem(&mut tx, &ctx, estrangeiro, None, None)
        .await
        .unwrap();
    assert_ne!(fora.contato_id, ana);
    assert_eq!(fora.telefone, estrangeiro);
    assert!(matches!(
        adicionar(&mut tx, &ctx, ana, "49000000000003", "celular", false)
            .await
            .unwrap(),
        DesfechoNumero::Feito { .. }
    ));

    let longos: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oraculo_contato WHERE tenant_id = $1 AND telefone = $2",
    )
    .bind(tenant.id)
    .bind(lid)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(longos, 0);

    // O par é do tenant: em outro, os mesmos dígitos são um número qualquer.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant LID B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    let dele = repo.salvar(&mut tx, &ctx_b, lid, None).await.unwrap();
    assert_eq!(dele.telefone.as_deref(), Some(lid));

    tx.rollback().await.unwrap();
}

/// F4a — os números do contato pela tela: repetido nas duas formas do celular,
/// de outro contato, principal sem mudar o destino das conversas, remoção só
/// sem conversa, teto e isolamento entre empresas usuárias.
#[tokio::test]
async fn test_numeros_do_contato_pela_tela() {
    use infrastructure_postgres::atendimentos::atendimentos::conversa_da_mensagem;
    use infrastructure_postgres::atendimentos::mensagens::resolver_destino_do_atendimento;
    use infrastructure_postgres::clientes::contato_numeros::{self as numeros, DesfechoNumero};
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F4a").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let (a, b) = ("5511988880001", "5511977770002");
    let ana = repo.salvar(&mut tx, &ctx, a, Some("Ana")).await.unwrap().id;
    let beto = repo
        .salvar(&mut tx, &ctx, "5511966660003", Some("Beto"))
        .await
        .unwrap()
        .id;
    let con = conexao_de(&mut tx, &ctx, a, ana).await;
    let conversa = conversa_da_mensagem(&mut tx, &ctx, a, None, None)
        .await
        .unwrap()
        .atendimento
        .id;

    let DesfechoNumero::Feito { numero_id: segundo } =
        numeros::adicionar(&mut tx, &ctx, ana, b, "trabalho", false)
            .await
            .unwrap()
    else {
        panic!("o segundo número entra");
    };
    // O mesmo celular sem o nono dígito já é dela; o do Beto é do Beto.
    assert_eq!(
        numeros::adicionar(&mut tx, &ctx, ana, "551177770002", "casa", false)
            .await
            .unwrap(),
        DesfechoNumero::Repetido
    );
    assert_eq!(
        numeros::adicionar(&mut tx, &ctx, ana, "551166660003", "casa", true)
            .await
            .unwrap(),
        DesfechoNumero::DeOutroContato {
            contato_id: beto,
            nome: "Beto".into()
        }
    );

    // Trocar o principal: o espelho acompanha, a conversa continua no número dela.
    sqlx::query("UPDATE oraculo_atendimento SET telefone_conversa = NULL WHERE id = $1")
        .bind(conversa)
        .execute(&mut *tx)
        .await
        .unwrap();
    numeros::atualizar(&mut tx, &ctx, ana, segundo, Some("casa"), true)
        .await
        .unwrap();
    let lista = numeros::listar(&mut tx, &ctx, ana).await.unwrap();
    assert_eq!(
        (
            lista[0].telefone.as_str(),
            lista[0].rotulo.as_str(),
            lista[0].principal
        ),
        (b, "casa", true)
    );
    assert!(!lista[1].principal);
    let coluna: String = sqlx::query_scalar("SELECT telefone FROM oraculo_contato WHERE id = $1")
        .bind(ana)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(coluna, b);
    assert_eq!(
        resolver_destino_do_atendimento(&mut tx, &ctx, conversa)
            .await
            .unwrap(),
        Some((con as i64, a.to_string()))
    );

    // Com conversa não sai; sem conversa sai, e o outro assume.
    let primeiro = lista[1].id;
    assert_eq!(
        numeros::remover(&mut tx, &ctx, ana, primeiro)
            .await
            .unwrap(),
        DesfechoNumero::ComConversa { conversas: 1 }
    );
    assert!(matches!(
        numeros::remover(&mut tx, &ctx, ana, segundo).await.unwrap(),
        DesfechoNumero::Feito { .. }
    ));
    let lista = numeros::listar(&mut tx, &ctx, ana).await.unwrap();
    assert_eq!(lista.len(), 1);
    assert!(lista[0].principal && lista[0].telefone == a);
    // O número removido fica livre, e o último não sai.
    let do_beto = numeros::listar(&mut tx, &ctx, beto).await.unwrap()[0].id;
    assert_eq!(
        numeros::remover(&mut tx, &ctx, beto, do_beto)
            .await
            .unwrap(),
        DesfechoNumero::Unico
    );
    assert!(matches!(
        numeros::adicionar(&mut tx, &ctx, beto, b, "celular", false)
            .await
            .unwrap(),
        DesfechoNumero::Feito { .. }
    ));

    // Só o identificador do WhatsApp: o telefone informado vira o principal, e
    // o identificador não pode voltar a ser.
    let lid = "82506422431828";
    let so_lid = conversa_da_mensagem(&mut tx, &ctx, lid, Some(lid), None)
        .await
        .unwrap()
        .contato_id;
    numeros::adicionar(&mut tx, &ctx, so_lid, "5511955550004", "celular", false)
        .await
        .unwrap();
    let lista = numeros::listar(&mut tx, &ctx, so_lid).await.unwrap();
    assert_eq!(lista[0].telefone, "5511955550004");
    assert_eq!(
        numeros::atualizar(&mut tx, &ctx, so_lid, lista[1].id, None, true)
            .await
            .unwrap(),
        DesfechoNumero::NaoReconhecido
    );

    // Teto.
    for i in 0..9 {
        let t = format!("551133330{i:03}");
        assert!(matches!(
            numeros::adicionar(&mut tx, &ctx, ana, &t, "outro", false)
                .await
                .unwrap(),
            DesfechoNumero::Feito { .. }
        ));
    }
    assert_eq!(
        numeros::adicionar(&mut tx, &ctx, ana, "551133330999", "outro", false)
            .await
            .unwrap(),
        DesfechoNumero::AcimaDoTeto
    );

    // Outra empresa usuária não vê nem muda, e o mesmo número é livre para ela.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F4a B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert!(numeros::listar(&mut tx, &ctx_b, ana)
        .await
        .unwrap()
        .is_empty());
    for r in [
        numeros::adicionar(&mut tx, &ctx_b, ana, a, "outro", true).await,
        numeros::atualizar(&mut tx, &ctx_b, ana, primeiro, Some("casa"), true).await,
        numeros::remover(&mut tx, &ctx_b, ana, primeiro).await,
    ] {
        assert_eq!(r.unwrap(), DesfechoNumero::NaoEncontrado);
    }
    assert!(numeros::travar_escolhido(&mut tx, &ctx_b, ana, primeiro)
        .await
        .is_err());

    tx.rollback().await.unwrap();
}
