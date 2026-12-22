use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::clientes::{
    clientes::{ClienteRepository, PostgresClienteRepository},
    contatos::{ContatoRepository, PostgresContatoRepository},
};

mod reformulacao;
mod uniao;

#[tokio::test]
async fn test_contato_crud_and_idempotence() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let contato_repo = PostgresContatoRepository;

    // Setup Tenant
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Contatos").await;

    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // 1. Criar Contato
    let telefone = "5511999998888";
    let contato = contato_repo
        .salvar(&mut tx, &ctx, telefone, Some("João Silva"))
        .await
        .expect("Falha ao salvar contato");

    assert_eq!(contato.telefone.as_deref(), Some(telefone));
    assert_eq!(contato.nome_contato.as_deref(), Some("João Silva"));
    assert!(contato.ativo);

    // 2. Buscar por ID e Telefone
    let contato_por_id = contato_repo
        .buscar_por_id(&mut tx, &ctx, contato.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(contato_por_id.id, contato.id);

    let contato_por_tel = contato_repo
        .buscar_por_telefone(&mut tx, &ctx, telefone)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(contato_por_tel.id, contato.id);

    // 3. Testar Idempotência (ON CONFLICT DO UPDATE)
    let contato_atualizado = contato_repo
        .salvar(&mut tx, &ctx, telefone, Some("João S. Silva"))
        .await
        .expect("Falha ao re-salvar contato");

    assert_eq!(contato_atualizado.id, contato.id);
    assert_eq!(
        contato_atualizado.nome_contato.as_deref(),
        Some("João S. Silva")
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn test_cliente_crud_and_m2m() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let cliente_repo = PostgresClienteRepository;
    let contato_repo = PostgresContatoRepository;

    // Setup Tenant
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Clientes").await;

    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // 1. Criar Cliente
    let cliente = cliente_repo
        .criar(
            &mut tx,
            &ctx,
            "Empresa Teste SA",
            Some("JURIDICA"),
            Some("12.345.678/0001-99"),
            None,
        )
        .await
        .expect("Falha ao criar cliente");

    assert_eq!(cliente.nome_fantasia, "Empresa Teste SA");
    assert_eq!(cliente.cnpj.as_deref(), Some("12.345.678/0001-99"));

    // 2. Buscar por ID e listar ativos
    let cliente_busca = cliente_repo
        .buscar_por_id(&mut tx, &ctx, cliente.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cliente_busca.id, cliente.id);

    let lista = cliente_repo
        .listar_ativos(&mut tx, &ctx, 10, 0)
        .await
        .unwrap();
    assert!(!lista.is_empty());
    assert_eq!(lista[0].id, cliente.id);

    // 3. Criar Contato para associar
    let contato = contato_repo
        .salvar(&mut tx, &ctx, "5511977776666", Some("Maria Souza"))
        .await
        .unwrap();

    // 4. M2M Associação
    cliente_repo
        .adicionar_contato(&mut tx, &ctx, cliente.id, contato.id)
        .await
        .expect("Falha ao associar contato ao cliente");

    // Listar contatos via query direta (sem método no trait)
    let contatos_associados: Vec<i32> = sqlx::query_scalar!(
        "SELECT contato_id FROM oraculo_cliente_contatos
         WHERE tenant_id = $1 AND cliente_id = $2",
        ctx.tenant_id,
        cliente.id
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(contatos_associados.len(), 1);
    assert_eq!(contatos_associados[0], contato.id);

    // 5. M2M Remoção
    cliente_repo
        .remover_contato(&mut tx, &ctx, cliente.id, contato.id)
        .await
        .expect("Falha ao remover associação de contato");

    let contatos_pos: Vec<i32> = sqlx::query_scalar!(
        "SELECT contato_id FROM oraculo_cliente_contatos
         WHERE tenant_id = $1 AND cliente_id = $2",
        ctx.tenant_id,
        cliente.id
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert!(contatos_pos.is_empty());

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn test_clientes_rls_isolation() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let cliente_repo = PostgresClienteRepository;
    let contato_repo = PostgresContatoRepository;

    // Criar Tenant A
    let tenant_a = criar_tenant_para_teste(&mut tx, "Tenant A Clientes").await;

    // 1. Criar cliente no Tenant A
    configurar_tenant_transacao(&mut tx, tenant_a.id).await;
    let ctx_a = criar_contexto_teste(tenant_a.id);
    let cliente_a = cliente_repo
        .criar(
            &mut tx,
            &ctx_a,
            "Cliente do Tenant A",
            Some("FISICA"),
            None,
            None,
        )
        .await
        .unwrap();

    let contato_a = contato_repo
        .salvar(&mut tx, &ctx_a, "5511966665555", Some("Contato A"))
        .await
        .unwrap();

    // 2. Criar Tenant B e tentar acessar registros do Tenant A
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant B Clientes").await;

    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);

    let busca_cliente = cliente_repo
        .buscar_por_id(&mut tx, &ctx_b, cliente_a.id)
        .await
        .unwrap();
    assert!(
        busca_cliente.is_none(),
        "Tenant B acessou cliente do Tenant A!"
    );

    let busca_contato = contato_repo
        .buscar_por_id(&mut tx, &ctx_b, contato_a.id)
        .await
        .unwrap();
    assert!(
        busca_contato.is_none(),
        "Tenant B acessou contato do Tenant A!"
    );

    let lista_contatos_b = contato_repo
        .buscar_por_telefone(&mut tx, &ctx_b, "5511966665555")
        .await
        .unwrap();
    assert!(
        lista_contatos_b.is_none(),
        "Tenant B enxergou contato do Tenant A por telefone!"
    );

    tx.rollback().await.unwrap();
}

/// V1 — a busca de cliente casa o documento digitado com máscara, e o
/// documento gravado com máscara em cadastro antigo. V3 — a sugestão de
/// vínculo acha o cliente pelo documento e some quando o contato já é dele.
#[tokio::test]
async fn test_busca_por_documento_com_mascara_e_sugestao_de_vinculo() {
    use infrastructure_postgres::atendimentos::atendimentos::{
        AtendimentoRepository, PostgresAtendimentoRepository,
    };
    use infrastructure_postgres::clientes::clientes::{self as repo, DadosCliente};
    use infrastructure_postgres::operacional::departamentos::{
        DepartamentoRepository, PostgresDepartamentoRepository,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Busca Documento").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let id_pf = repo::criar_cliente(
        &mut tx,
        &ctx,
        &DadosCliente {
            nome_fantasia: "Padaria Sol".into(),
            tipo: Some("pf".into()),
            cpf: Some("52998224725".into()),
            ..Default::default()
        },
    )
    .await
    .expect("Falha ao criar cliente PF");
    // Cadastro antigo: documento gravado com a máscara.
    let antigo = PostgresClienteRepository
        .criar(
            &mut tx,
            &ctx,
            "Empresa Antiga",
            Some("pj"),
            Some("11.222.333/0001-81"),
            None,
        )
        .await
        .expect("Falha ao criar cliente antigo");

    let ids = |lista: Vec<repo::ClienteResumo>| lista.into_iter().map(|c| c.id).collect::<Vec<_>>();
    let com_mascara = repo::listar_clientes(&mut tx, &ctx, "529.982.247-25", false, 10)
        .await
        .unwrap();
    assert_eq!(ids(com_mascara), vec![id_pf]);
    let so_digitos = repo::listar_clientes(&mut tx, &ctx, "52998224725", false, 10)
        .await
        .unwrap();
    assert_eq!(ids(so_digitos), vec![id_pf]);
    let antigo_por_digitos = repo::listar_clientes(&mut tx, &ctx, "11222333000181", false, 10)
        .await
        .unwrap();
    assert_eq!(ids(antigo_por_digitos), vec![antigo.id]);
    // Termo com letra procura nome: os dígitos dele não casam documento.
    let nome_com_numero = repo::listar_clientes(&mut tx, &ctx, "Loja 2247", false, 10)
        .await
        .unwrap();
    assert!(nome_com_numero.is_empty());

    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &ctx, "Suporte", None)
        .await
        .unwrap();
    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511955554444", Some("Cliente Sugestão"))
        .await
        .unwrap();
    let atendimento = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, Some(depto.id), None, None)
        .await
        .unwrap();

    let a = atendimento.id;
    assert_eq!(
        repo::cliente_do_documento_sem_vinculo(&mut tx, &ctx, a, "529.982.247-25")
            .await
            .unwrap(),
        Some(id_pf)
    );
    assert_eq!(
        repo::cliente_do_documento_sem_vinculo(&mut tx, &ctx, a, "11222333000181")
            .await
            .unwrap(),
        Some(antigo.id),
        "documento gravado com máscara tem de casar pelos dígitos"
    );
    // C0 (plano 44): CNPJ alfanumérico casa na busca (sem diferenciar
    // maiúsculas) e na sugestão de vínculo, com ou sem máscara.
    let id_alfa = repo::criar_cliente(
        &mut tx,
        &ctx,
        &DadosCliente {
            nome_fantasia: "Loja Alfanumérica".into(),
            tipo: Some("pj".into()),
            cnpj: Some("00000000E08G12".into()),
            ..Default::default()
        },
    )
    .await
    .expect("Falha ao criar cliente com CNPJ alfanumérico");
    let por_letras = repo::listar_clientes(&mut tx, &ctx, "e08g", false, 10)
        .await
        .unwrap();
    assert_eq!(ids(por_letras), vec![id_alfa]);
    assert_eq!(
        repo::cliente_do_documento_sem_vinculo(&mut tx, &ctx, a, "00.000.000/e08g-12")
            .await
            .unwrap(),
        Some(id_alfa)
    );
    // Documento válido que ninguém tem, e documento de tamanho errado.
    assert_eq!(
        repo::cliente_do_documento_sem_vinculo(&mut tx, &ctx, a, "11144477735")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        repo::cliente_do_documento_sem_vinculo(&mut tx, &ctx, a, "5299822472")
            .await
            .unwrap(),
        None
    );

    // Contato já ligado ao cliente: não há o que sugerir.
    assert!(
        repo::vincular_contato(&mut tx, &ctx, id_pf, contato.id, true)
            .await
            .unwrap()
    );
    assert_eq!(
        repo::cliente_do_documento_sem_vinculo(&mut tx, &ctx, a, "52998224725")
            .await
            .unwrap(),
        None
    );

    tx.rollback().await.unwrap();
}

/// V4 — CPF repetido no mesmo tenant vira `UniqueViolation`, que o
/// `data_postgres` devolve como conflito legível em vez de erro de banco.
#[tokio::test]
async fn test_documento_repetido_vira_violacao_de_unicidade() {
    use infrastructure_postgres::clientes::clientes::{self as repo, DadosCliente};
    use infrastructure_postgres::DbError;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Documento Repetido").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let dados = DadosCliente {
        nome_fantasia: "Primeiro".into(),
        tipo: Some("pf".into()),
        cpf: Some("52998224725".into()),
        ..Default::default()
    };
    repo::criar_cliente(&mut tx, &ctx, &dados)
        .await
        .expect("Falha ao criar o primeiro cliente");
    let repetido = repo::criar_cliente(
        &mut tx,
        &ctx,
        &DadosCliente {
            nome_fantasia: "Segundo".into(),
            ..dados.clone()
        },
    )
    .await;
    assert!(
        matches!(repetido, Err(DbError::UniqueViolation(_))),
        "esperava UniqueViolation"
    );

    // A transação ficou abortada pela violação; nada mais roda nela.
    tx.rollback().await.unwrap();
}

/// O que o teste do encadeamento colhe antes de limpar o banco.
struct ColhidoDoEncadeamento {
    cliente_id: i32,
    com_busca_falha: Result<(bool, Option<i32>), infrastructure_postgres::DbError>,
    depois_da_falha: Vec<serde_json::Value>,
    com_busca_ok: Result<(bool, Option<i32>), infrastructure_postgres::DbError>,
    depois_do_ok: Vec<serde_json::Value>,
    sem_documento: Result<(bool, Option<i32>), infrastructure_postgres::DbError>,
    marcou_manual: bool,
    com_gente_no_caminho: Result<(bool, Option<i32>), infrastructure_postgres::DbError>,
}

/// V3 — o encadeamento que o `gravar_campos_extraidos` do `data_postgres`
/// usa para o campo de CPF/CNPJ: grava o valor e procura o cliente a sugerir,
/// na mesma transação.
///
/// Diferente dos testes acima, este confirma as transações de verdade (como
/// o E2E): o que se prova é justamente o que fica no banco depois de cada
/// chamada. A falha da busca é provocada do único jeito que não exige
/// injeção de defeito: um contexto que pode gravar o valor
/// (`atendimentos:write`) e não pode ler clientes (`clientes:read`).
#[tokio::test]
async fn test_valor_da_ia_e_sugestao_de_vinculo_na_mesma_transacao() {
    use infrastructure_postgres::atendimentos::atendimentos::{
        AtendimentoRepository, PostgresAtendimentoRepository,
    };
    use infrastructure_postgres::atendimentos::campos::{
        CampoPersonalizadoRepository, PostgresCampoPersonalizadoRepository,
        PostgresValorCampoRepository, ValorCampoRepository,
    };
    use infrastructure_postgres::clientes::clientes::{
        self as repo, DadosCliente, ValorExtraidoPelaIa,
    };
    use infrastructure_postgres::connection::run_in_tenant_transaction;
    use infrastructure_postgres::{DbError, RequestContext};
    use sqlx::PgPool;

    const CPF: &str = "52998224725";

    /// Uma chamada do encadeamento na sua própria transação, confirmada só
    /// se der certo — é o que o adaptador do `data_postgres` faz.
    async fn gravar(
        pool: &PgPool,
        ctx: &RequestContext,
        extraido: ValorExtraidoPelaIa,
        documento: Option<&'static str>,
    ) -> Result<(bool, Option<i32>), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(pool, ctx.tenant_id, |mut tx| async move {
            let desfecho =
                repo::gravar_valor_da_ia_e_sugerir_vinculo(&mut tx, &ctx, extraido, documento)
                    .await?;
            Ok((desfecho, tx))
        })
        .await
    }

    /// O que está gravado no atendimento, lido em transação independente.
    async fn valores_gravados(
        pool: &PgPool,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Vec<serde_json::Value> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(pool, ctx.tenant_id, |mut tx| async move {
            let linhas = PostgresValorCampoRepository
                .listar_por_atendimento(&mut tx, &ctx, atendimento_id)
                .await?;
            let valores: Vec<serde_json::Value> = linhas.into_iter().map(|l| l.valor).collect();
            Ok((valores, tx))
        })
        .await
        .expect("Falha ao ler os valores gravados")
    }

    let pool = obter_pool_teste().await;
    let mut tx0 = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx0, "Tenant Encadeamento Sugestão").await;
    tx0.commit().await.unwrap();
    let tenant_id = tenant.id;
    let ctx = criar_contexto_teste(tenant_id);
    // Grava valor de campo, mas não lê clientes: a busca da sugestão falha.
    let ctx_sem_clientes = RequestContext {
        tenant_id,
        user_id: 1,
        user_scopes: vec!["atendimentos:read".into(), "atendimentos:write".into()],
        flow_permissions: Vec::new(),
    };

    let preparo: Result<(i32, i32, i64), DbError> = {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&pool, tenant_id, |mut tx| async move {
            let cliente_id = repo::criar_cliente(
                &mut tx,
                &ctx,
                &DadosCliente {
                    nome_fantasia: "Padaria Sol".into(),
                    tipo: Some("pf".into()),
                    cpf: Some(CPF.into()),
                    ..Default::default()
                },
            )
            .await?;
            let contato = PostgresContatoRepository
                .salvar(&mut tx, &ctx, "5511944443333", Some("Cliente Encadeamento"))
                .await?;
            let atendimento = PostgresAtendimentoRepository
                .criar(&mut tx, &ctx, contato.id, None, None, None)
                .await?;
            let campo = PostgresCampoPersonalizadoRepository
                .criar(
                    &mut tx,
                    &ctx,
                    "cpf_do_cliente",
                    "CPF",
                    "GLOBAL",
                    "cpf",
                    None,
                )
                .await?;
            Ok(((cliente_id, atendimento.id, campo.id), tx))
        })
        .await
    };

    // Tudo o que o teste observa é colhido antes da limpeza; as asserções
    // ficam para o fim, para o tenant não sobrar no banco quando uma falha.
    let mut colhido = None;
    if let Ok((cliente_id, atendimento_id, campo_id)) = preparo {
        let extraido = || ValorExtraidoPelaIa {
            atendimento_id,
            campo_id,
            valor: serde_json::json!(CPF),
            confianca: 0.9,
            mensagem_origem_id: None,
        };

        // 1. Busca falha: erro para quem chama, transação não confirmada.
        let com_busca_falha = gravar(&pool, &ctx_sem_clientes, extraido(), Some(CPF)).await;
        let depois_da_falha = valores_gravados(&pool, &ctx, atendimento_id).await;

        // 2. Busca ok: o valor entra e a sugestão sai.
        let com_busca_ok = gravar(&pool, &ctx, extraido(), Some(CPF)).await;
        let depois_do_ok = valores_gravados(&pool, &ctx, atendimento_id).await;

        // 3. Documento regravado igual: o chamador não manda documento, e
        //    não há busca nem sugestão repetida — com este contexto a busca
        //    daria erro, e não dá.
        let sem_documento = gravar(&pool, &ctx_sem_clientes, extraido(), None).await;

        // 4. Gente no caminho: o valor não é regravado e nem se procura
        //    cliente (de novo, a busca daria erro com este contexto).
        let marcou_manual = run_in_tenant_transaction(&pool, tenant_id, |mut tx| async move {
            sqlx::query(
                "UPDATE atu_valor_campo SET origem = 'MANUAL' \
                 WHERE tenant_id = $1 AND atendimento_id = $2",
            )
            .bind(tenant_id)
            .bind(atendimento_id)
            .execute(&mut *tx)
            .await?;
            Ok(((), tx))
        })
        .await
        .is_ok();
        let com_gente_no_caminho = gravar(&pool, &ctx_sem_clientes, extraido(), Some(CPF)).await;

        colhido = Some(ColhidoDoEncadeamento {
            cliente_id,
            com_busca_falha,
            depois_da_falha,
            com_busca_ok,
            depois_do_ok,
            sem_documento,
            marcou_manual,
            com_gente_no_caminho,
        });
    }

    // Limpeza: o tenant leva junto cliente, contato, atendimento e campo.
    let limpou = run_in_tenant_transaction(&pool, tenant_id, |mut tx| async move {
        sqlx::query("DELETE FROM tenants_tenant WHERE id = $1")
            .bind(tenant_id)
            .execute(&mut *tx)
            .await?;
        Ok(((), tx))
    })
    .await
    .is_ok();

    let c = colhido.expect("Falha ao preparar cliente, contato, atendimento e campo");
    assert!(limpou, "Falha ao apagar o tenant de teste");

    assert!(
        matches!(c.com_busca_falha, Err(DbError::PermissionDenied)),
        "a falha da busca tem de chegar a quem chama"
    );
    assert!(
        c.depois_da_falha.is_empty(),
        "com a busca falhando, o valor não pode ficar gravado"
    );

    assert!(
        matches!(c.com_busca_ok, Ok((true, Some(id))) if id == c.cliente_id),
        "com a busca funcionando, o valor entra e o cliente do documento é sugerido"
    );
    assert_eq!(c.depois_do_ok, vec![serde_json::json!(CPF)]);

    assert!(
        matches!(c.sem_documento, Ok((true, None))),
        "sem documento não há busca: grava e não sugere"
    );

    assert!(c.marcou_manual, "Falha ao marcar o valor como manual");
    assert!(
        matches!(c.com_gente_no_caminho, Ok((false, None))),
        "valor que a IA não gravou não gera busca nem sugestão"
    );
}

/// F0 — telefone canônico: o mesmo celular com e sem o nono dígito é um
/// contato só. O webhook grava o JID (`558897141275`, sem o nove em muitos
/// DDDs) e o operador digita o número atual (`5588997141275`).
#[tokio::test]
async fn test_telefone_com_e_sem_nono_digito_cai_na_mesma_linha() {
    use infrastructure_postgres::clientes::contatos::EdicaoContato;
    use infrastructure_postgres::DbError;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;

    let tenant_a = criar_tenant_para_teste(&mut tx, "Tenant F0 A").await;
    configurar_tenant_transacao(&mut tx, tenant_a.id).await;
    let ctx_a = criar_contexto_teste(tenant_a.id);

    // A mensagem chega primeiro, pelo JID sem o nove.
    let pelo_webhook = repo
        .salvar(&mut tx, &ctx_a, "558897141275", Some("Cliente"))
        .await
        .unwrap();

    // A próxima mensagem com o nove (outra forma do mesmo número) cai na mesma
    // linha, e o telefone gravado não muda.
    let de_novo = repo
        .salvar(&mut tx, &ctx_a, "5588997141275", None)
        .await
        .unwrap();
    assert_eq!(de_novo.id, pelo_webhook.id);
    assert_eq!(de_novo.telefone.as_deref(), Some("558897141275"));

    // Busca pela forma digitada acha a linha do webhook.
    let achado = repo
        .buscar_por_telefone(&mut tx, &ctx_a, "5588997141275")
        .await
        .unwrap()
        .expect("a forma com o nove acha o contato gravado sem ele");
    assert_eq!(achado.id, pelo_webhook.id);

    // Cadastro manual do mesmo número, digitado com o nove, é recusado como
    // duplicado — não cria a segunda linha.
    let manual = repo
        .criar_manual(&mut tx, &ctx_a, "5588997141275", Some("Outro"), None)
        .await;
    assert!(
        matches!(manual, Err(DbError::UniqueViolation(_))),
        "o mesmo celular em outra forma tem de ser duplicado: {manual:?}"
    );

    // O nome de perfil do evento CONTACTS (JID com o nove) atualiza a mesma linha.
    let perfil = infrastructure_postgres::clientes::contatos::atualizar_perfil_whatsapp(
        &mut tx,
        &ctx_a,
        "5588997141275",
        Some("Perfil"),
    )
    .await
    .unwrap();
    assert_eq!(perfil, Some(pelo_webhook.id));

    // Editar OUTRO contato para a forma equivalente também é duplicado; o
    // próprio contato pode trocar para a forma com o nove.
    let outro = repo
        .salvar(&mut tx, &ctx_a, "5511977776666", None)
        .await
        .unwrap();
    let edicao_alheia = repo
        .atualizar(
            &mut tx,
            &ctx_a,
            outro.id,
            EdicaoContato {
                telefone: Some("5588997141275".into()),
                ..Default::default()
            },
        )
        .await;
    assert!(matches!(edicao_alheia, Err(DbError::UniqueViolation(_))));
    let edicao_propria = repo
        .atualizar(
            &mut tx,
            &ctx_a,
            pelo_webhook.id,
            EdicaoContato {
                telefone: Some("5588997141275".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(edicao_propria);

    // RLS: o tenant B, com a mesma forma, não enxerga nem herda a linha do A.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F0 B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert!(repo
        .buscar_por_telefone(&mut tx, &ctx_b, "558897141275")
        .await
        .unwrap()
        .is_none());
    let do_b = repo
        .salvar(&mut tx, &ctx_b, "558897141275", None)
        .await
        .unwrap();
    assert_ne!(do_b.id, pelo_webhook.id);
    assert_eq!(do_b.tenant_id, tenant_b.id);

    tx.rollback().await.unwrap();
}

/// F1 — a linha da lista traz a última verificação da foto, e o JSON sai
/// achatado (os campos do contato no mesmo nível), como o `runtime_api` lê.
#[tokio::test]
async fn test_lista_de_contatos_traz_a_verificacao_da_foto() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F1 Foto").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let contato = repo
        .salvar(&mut tx, &ctx, "5511955554444", Some("Com Foto"))
        .await
        .unwrap();

    let lista = repo
        .listar_por_tenant(&mut tx, &ctx, None, 50)
        .await
        .unwrap();
    let linha = lista.iter().find(|c| c.id == contato.id).unwrap();
    assert!(linha.foto_verificada_em.is_none(), "nunca verificada");

    let json = serde_json::to_value(linha).unwrap();
    assert_eq!(json["id"], serde_json::json!(contato.id));
    assert!(json.get("contato").is_none(), "o contato sai achatado");
    assert!(json.get("foto_verificada_em").is_some());

    sqlx::query(
        "UPDATE oraculo_contato SET foto_verificada_em = NOW() WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant.id)
    .bind(contato.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    let lista = repo
        .listar_por_tenant(&mut tx, &ctx, None, 50)
        .await
        .unwrap();
    let linha = lista.iter().find(|c| c.id == contato.id).unwrap();
    assert!(linha.foto_verificada_em.is_some());

    tx.rollback().await.unwrap();
}

/// F2 — liga o padrão de IA do contato novo do tenant pela configuração
/// avançada (o mesmo caminho do painel).
async fn definir_padrao_ia_contato_novo(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: uuid::Uuid,
    valor: bool,
) {
    use infrastructure_postgres::tenants::config_avancada::{atualizar, ConfigAvancada};
    atualizar(
        tx,
        tenant_id,
        &ConfigAvancada {
            ia_contato_novo: Some(valor),
            ..Default::default()
        },
    )
    .await
    .expect("falha ao gravar o padrão de IA do contato novo");
}

async fn ia_de(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ctx: &infrastructure_postgres::RequestContext,
    contato_id: i32,
) -> Option<bool> {
    infrastructure_postgres::clientes::contatos::ia_ativa_do_contato(tx, ctx, contato_id)
        .await
        .unwrap()
}

/// F2 (decisão 13) — o contato NOVO nasce com a IA conforme o padrão do
/// tenant; tenant sem linha de configuração é fábrica (desligada); contato
/// existente nunca muda de estado ao receber mensagem.
#[tokio::test]
async fn test_contato_novo_nasce_com_o_padrao_de_ia_do_tenant() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;

    // Tenant sem linha de configuração: fábrica, desligada.
    let sem_config = criar_tenant_para_teste(&mut tx, "Tenant F2 sem config").await;
    configurar_tenant_transacao(&mut tx, sem_config.id).await;
    let ctx = criar_contexto_teste(sem_config.id);
    let c = repo
        .salvar(&mut tx, &ctx, "5511900000001", None)
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx, c.id).await, Some(false));

    // Tenant com o padrão desligado: salvar e criar_manual nascem desligados.
    let desligado = criar_tenant_para_teste(&mut tx, "Tenant F2 desligado").await;
    configurar_tenant_transacao(&mut tx, desligado.id).await;
    definir_padrao_ia_contato_novo(&mut tx, desligado.id, false).await;
    let ctx_d = criar_contexto_teste(desligado.id);
    let pela_mensagem = repo
        .salvar(&mut tx, &ctx_d, "5511900000002", None)
        .await
        .unwrap();
    let manual = repo
        .criar_manual(&mut tx, &ctx_d, "5511900000003", Some("Manual"), None)
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx_d, pela_mensagem.id).await, Some(false));
    assert_eq!(ia_de(&mut tx, &ctx_d, manual.id).await, Some(false));

    // A nova mensagem do mesmo contato (ON CONFLICT) não liga a IA dele.
    repo.salvar(&mut tx, &ctx_d, "5511900000002", Some("Nome"))
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx_d, pela_mensagem.id).await, Some(false));

    // Mudar o padrão do tenant não altera contato existente.
    definir_padrao_ia_contato_novo(&mut tx, desligado.id, true).await;
    assert_eq!(ia_de(&mut tx, &ctx_d, pela_mensagem.id).await, Some(false));
    assert_eq!(ia_de(&mut tx, &ctx_d, manual.id).await, Some(false));

    // Com o padrão ligado, o contato novo nasce ligado (salvar e manual).
    let novo = repo
        .salvar(&mut tx, &ctx_d, "5511900000004", None)
        .await
        .unwrap();
    let novo_manual = repo
        .criar_manual(&mut tx, &ctx_d, "5511900000005", None, None)
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx_d, novo.id).await, Some(true));
    assert_eq!(ia_de(&mut tx, &ctx_d, novo_manual.id).await, Some(true));

    // ...e a mensagem seguinte (ON CONFLICT) não desliga um contato ligado,
    // mesmo depois de o padrão voltar a FALSE.
    definir_padrao_ia_contato_novo(&mut tx, desligado.id, false).await;
    repo.salvar(&mut tx, &ctx_d, "5511900000004", None)
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx_d, novo.id).await, Some(true));

    // RLS: o padrão ligado do tenant A não vale para o tenant B (sem config).
    let tenant_a = criar_tenant_para_teste(&mut tx, "Tenant F2 A").await;
    configurar_tenant_transacao(&mut tx, tenant_a.id).await;
    definir_padrao_ia_contato_novo(&mut tx, tenant_a.id, true).await;
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F2 B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    let do_b = repo
        .salvar(&mut tx, &ctx_b, "5511900000006", None)
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx_b, do_b.id).await, Some(false));

    tx.rollback().await.unwrap();
}

/// F2 — o interruptor por contato: grava, aparece na lista e respeita a RLS
/// (o tenant B não altera o contato do tenant A, e a resposta é a mesma de
/// um id inexistente).
#[tokio::test]
async fn test_definir_ia_do_contato_com_rls() {
    use infrastructure_postgres::clientes::contatos::definir_ia;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;

    let tenant_a = criar_tenant_para_teste(&mut tx, "Tenant F2 RLS A").await;
    configurar_tenant_transacao(&mut tx, tenant_a.id).await;
    definir_padrao_ia_contato_novo(&mut tx, tenant_a.id, true).await;
    let ctx_a = criar_contexto_teste(tenant_a.id);
    let contato = repo
        .salvar(&mut tx, &ctx_a, "5511911112222", Some("Cliente A"))
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx_a, contato.id).await, Some(true));

    assert!(definir_ia(&mut tx, &ctx_a, contato.id, false)
        .await
        .unwrap());
    assert_eq!(ia_de(&mut tx, &ctx_a, contato.id).await, Some(false));
    let lista = repo
        .listar_por_tenant(&mut tx, &ctx_a, None, 50)
        .await
        .unwrap();
    let linha = lista.iter().find(|c| c.id == contato.id).unwrap();
    assert!(!linha.ia_ativa, "a lista mostra a IA desligada");
    let json = serde_json::to_value(linha).unwrap();
    assert_eq!(json["ia_ativa"], serde_json::json!(false));

    // Id inexistente: false, sem erro.
    assert!(!definir_ia(&mut tx, &ctx_a, i32::MAX, true).await.unwrap());

    // Tenant B tenta religar o contato do A: não acha, e o A fica desligado.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F2 RLS B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert!(!definir_ia(&mut tx, &ctx_b, contato.id, true).await.unwrap());
    assert_eq!(ia_de(&mut tx, &ctx_b, contato.id).await, None);
    configurar_tenant_transacao(&mut tx, tenant_a.id).await;
    assert_eq!(ia_de(&mut tx, &ctx_a, contato.id).await, Some(false));

    // Sem `clientes:write` (nem admin) não altera.
    let leitor = infrastructure_postgres::RequestContext {
        user_scopes: vec!["clientes:read".into()],
        ..criar_contexto_teste(tenant_a.id)
    };
    assert!(definir_ia(&mut tx, &leitor, contato.id, true)
        .await
        .is_err());

    tx.rollback().await.unwrap();
}

/// F2 — a fábrica da coluna: uma linha que nenhum caminho de código decidir
/// nasce com a IA desligada, e o padrão do tenant nasce desligado.
#[tokio::test]
async fn test_fabrica_da_ia_do_contato_e_desligada() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let padroes: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT table_name::text, column_default::text
           FROM information_schema.columns
          WHERE (table_name = 'oraculo_contato' AND column_name = 'ia_ativa')
             OR (table_name = 'tenants_tenantconfig' AND column_name = 'ia_contato_novo')
          ORDER BY table_name",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(padroes.len(), 2, "as duas colunas existem: {padroes:?}");
    for (tabela, padrao) in padroes {
        assert_eq!(padrao.as_deref(), Some("false"), "fábrica de {tabela}");
    }

    tx.rollback().await.unwrap();
}

/// F6 — ativar/desativar a IA de todos os contatos da busca: contagens,
/// dois passos, divergência, teto, excluídos e inativos fora, RLS e
/// equivalência com a lista da tela.
#[tokio::test]
async fn test_ia_em_lote_conta_confirma_e_respeita_o_escopo() {
    use infrastructure_postgres::clientes::contatos::{
        definir_ia, ia_em_lote, ContagemIaLote, DesfechoIaLote,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F6 Lote").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    definir_padrao_ia_contato_novo(&mut tx, tenant.id, true).await;
    let ctx = criar_contexto_teste(tenant.id);

    let mut ids = Vec::new();
    for (i, nome) in ["Lote Ana", "Lote Bia", "Lote Caio"].iter().enumerate() {
        let c = repo
            .salvar(&mut tx, &ctx, &format!("55119700000{i:02}"), Some(nome))
            .await
            .unwrap();
        ids.push(c.id);
    }
    // Já desligado: conta em `ja_no_estado`, não é reescrito.
    let ja_desligado = repo
        .salvar(&mut tx, &ctx, "5511970000010", Some("Lote Dora"))
        .await
        .unwrap();
    definir_ia(&mut tx, &ctx, ja_desligado.id, false)
        .await
        .unwrap();
    // Inativo: fora do lote, contado à parte.
    let inativo = repo
        .salvar(&mut tx, &ctx, "5511970000011", Some("Lote Edu"))
        .await
        .unwrap();
    repo.desativar(&mut tx, &ctx, inativo.id, false)
        .await
        .unwrap();
    // Excluído: nunca entra.
    let excluido = repo
        .salvar(&mut tx, &ctx, "5511970000012", Some("Lote Fabi"))
        .await
        .unwrap();
    sqlx::query("UPDATE oraculo_contato SET excluido_em = NOW() WHERE tenant_id = $1 AND id = $2")
        .bind(tenant.id)
        .bind(excluido.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    // Fora da busca.
    let fora = repo
        .salvar(&mut tx, &ctx, "5511970000013", Some("Outro Gil"))
        .await
        .unwrap();

    let esperado_simulado = ContagemIaLote {
        total_no_filtro: 4,
        a_alterar: 3,
        ja_no_estado: 1,
        ignorados_inativos: 1,
        na_lista_branca: 0,
    };

    // 1. Simulação: as quatro contagens, nada alterado.
    let sim = ia_em_lote(&mut tx, &ctx, Some("Lote"), false, true, None, 5_000)
        .await
        .unwrap();
    assert_eq!(sim, DesfechoIaLote::Simulado(esperado_simulado));
    for id in &ids {
        assert_eq!(ia_de(&mut tx, &ctx, *id).await, Some(true));
    }

    // 2. Esperado divergente: nada muda, contagem nova devolvida.
    let div = ia_em_lote(&mut tx, &ctx, Some("Lote"), false, false, Some(2), 5_000)
        .await
        .unwrap();
    assert_eq!(div, DesfechoIaLote::Divergente(esperado_simulado));
    for id in &ids {
        assert_eq!(ia_de(&mut tx, &ctx, *id).await, Some(true));
    }

    // 3. Equivalência: o lote alcança exatamente os ativos que a lista mostra
    //    para a mesma busca.
    let da_lista: Vec<i32> = {
        let mut v: Vec<i32> = repo
            .listar_por_tenant(&mut tx, &ctx, Some("Lote"), 10_000)
            .await
            .unwrap()
            .iter()
            .filter(|c| c.ativo && c.ia_ativa)
            .map(|c| c.id)
            .collect();
        v.sort_unstable();
        v
    };

    // 4. Confirmação: altera só os ativos que divergem.
    let apl = ia_em_lote(&mut tx, &ctx, Some("Lote"), false, false, Some(3), 5_000)
        .await
        .unwrap();
    let mut esperados = ids.clone();
    esperados.sort_unstable();
    assert_eq!(
        apl,
        DesfechoIaLote::Aplicado {
            contagem: esperado_simulado,
            alterados: esperados.clone(),
        }
    );
    assert_eq!(da_lista, esperados, "lote = o que a lista mostra");
    for id in &ids {
        assert_eq!(ia_de(&mut tx, &ctx, *id).await, Some(false));
    }
    // Inativo, excluído e o de fora da busca ficaram como estavam.
    assert_eq!(ia_de(&mut tx, &ctx, inativo.id).await, Some(true));
    assert_eq!(ia_de(&mut tx, &ctx, excluido.id).await, Some(true));
    assert_eq!(ia_de(&mut tx, &ctx, fora.id).await, Some(true));

    // 5. Teto: com a busca vazia (todos do tenant) são 4 a ligar; teto 3
    //    recusa tudo, inclusive na simulação, e nada muda.
    let teto = ia_em_lote(&mut tx, &ctx, None, true, false, Some(4), 3)
        .await
        .unwrap();
    assert!(matches!(teto, DesfechoIaLote::AcimaDoTeto(c) if c.a_alterar == 4));
    let teto_sim = ia_em_lote(&mut tx, &ctx, None, true, true, None, 3)
        .await
        .unwrap();
    assert!(matches!(teto_sim, DesfechoIaLote::AcimaDoTeto(_)));
    for id in &ids {
        assert_eq!(ia_de(&mut tx, &ctx, *id).await, Some(false));
    }

    // 6. Busca vazia = todos do tenant (ativos): ligar devolve os 4 da busca
    //    "Lote" que estão desligados; o de fora já estava ligado.
    let todos = ia_em_lote(&mut tx, &ctx, None, true, true, None, 5_000)
        .await
        .unwrap();
    assert_eq!(
        todos,
        DesfechoIaLote::Simulado(ContagemIaLote {
            total_no_filtro: 5,
            a_alterar: 4,
            ja_no_estado: 1,
            ignorados_inativos: 1,
            na_lista_branca: 0,
        })
    );

    // 7. O lote não muda o padrão do tenant, e o contato novo nasce por ele.
    let padrao: bool =
        sqlx::query_scalar("SELECT ia_contato_novo FROM tenants_tenantconfig WHERE tenant_id = $1")
            .bind(tenant.id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert!(padrao, "o lote não altera ia_contato_novo");
    let depois = repo
        .salvar(&mut tx, &ctx, "5511970000014", Some("Lote Novo"))
        .await
        .unwrap();
    assert_eq!(ia_de(&mut tx, &ctx, depois.id).await, Some(true));

    // 8. Sem clientes:write o lote é recusado.
    let leitor = infrastructure_postgres::RequestContext {
        user_scopes: vec!["clientes:read".into()],
        ..criar_contexto_teste(tenant.id)
    };
    assert!(ia_em_lote(&mut tx, &leitor, None, true, true, None, 5_000)
        .await
        .is_err());

    // 9. RLS: o lote do tenant B (busca vazia) não toca o tenant A.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F6 B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    let do_b = ia_em_lote(&mut tx, &ctx_b, None, true, false, Some(0), 5_000)
        .await
        .unwrap();
    assert_eq!(
        do_b,
        DesfechoIaLote::Aplicado {
            contagem: ContagemIaLote::default(),
            alterados: vec![],
        }
    );
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    for id in &ids {
        assert_eq!(ia_de(&mut tx, &ctx, *id).await, Some(false));
    }

    tx.rollback().await.unwrap();
}

/// F4 — a miniatura da lista é a última imagem que o contato mandou, já no
/// R2 e não purgada, e só aparece para quem vê conversas do fluxo dela.
#[tokio::test]
async fn test_miniatura_da_lista_respeita_imagem_purga_e_fluxo() {
    use infrastructure_postgres::atendimentos::atendimentos::{
        AtendimentoRepository, PostgresAtendimentoRepository,
    };
    use infrastructure_postgres::operacional::departamentos::{
        DepartamentoRepository, PostgresDepartamentoRepository,
    };
    use infrastructure_postgres::operacional::fluxos::{
        FluxoAtendimentoRepository, PostgresFluxoAtendimentoRepository,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F4 Miniatura").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let admin = criar_contexto_teste(tenant.id);

    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &admin, "Vendas", None)
        .await
        .unwrap();
    let fluxo_a = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &admin, depto.id, "Fluxo A", None)
        .await
        .unwrap();
    let fluxo_b = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &admin, depto.id, "Fluxo B", None)
        .await
        .unwrap();
    let com_imagem = repo
        .salvar(&mut tx, &admin, "5511960000001", Some("Com Imagem"))
        .await
        .unwrap();
    let sem_imagem = repo
        .salvar(&mut tx, &admin, "5511960000002", Some("Sem Imagem"))
        .await
        .unwrap();
    let conversa = PostgresAtendimentoRepository
        .criar(
            &mut tx,
            &admin,
            com_imagem.id,
            Some(depto.id),
            Some(fluxo_a.id),
            None,
        )
        .await
        .unwrap();

    // (tipo, remetente, chave, minutos atrás, purgada)
    let mensagens = [
        (
            "imagem",
            "5511960000001",
            "media/t/1/image/velha",
            30,
            false,
        ),
        ("imagem", "5511960000001", "media/t/1/image/nova", 20, false),
        // Mandada pelo atendente: não é imagem do contato.
        (
            "imagem",
            "atendente",
            "media/t/1/image/do-atendente",
            10,
            false,
        ),
        // Mais nova, mas purgada pela retenção.
        (
            "imagem",
            "5511960000001",
            "media/t/1/image/purgada",
            5,
            true,
        ),
        // Documento não vira miniatura.
        (
            "documento",
            "5511960000001",
            "media/t/1/document/doc",
            1,
            false,
        ),
    ];
    for (tipo, remetente, chave, minutos, purgada) in mensagens {
        sqlx::query(
            "INSERT INTO oraculo_mensagem
                 (tenant_id, atendimento_id, tipo, conteudo, remetente, arquivo_midia,
                  timestamp, midia_purgada_em)
             VALUES ($1, $2, $3, '', $4, $5, NOW() - ($6::text || ' minutes')::interval,
                     CASE WHEN $7 THEN NOW() END)",
        )
        .bind(tenant.id)
        .bind(conversa.id)
        .bind(tipo)
        .bind(remetente)
        .bind(chave)
        .bind(minutos.to_string())
        .bind(purgada)
        .execute(&mut *tx)
        .await
        .unwrap();
    }

    async fn miniatura_de(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        ctx: &infrastructure_postgres::RequestContext,
        contato_id: i32,
    ) -> Option<String> {
        PostgresContatoRepository
            .listar_por_tenant(tx, ctx, None, 50)
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.id == contato_id)
            .expect("contato na lista")
            .miniatura_chave
    }

    // Administrador: a última imagem do contato, não purgada.
    assert_eq!(
        miniatura_de(&mut tx, &admin, com_imagem.id)
            .await
            .as_deref(),
        Some("media/t/1/image/nova")
    );
    assert_eq!(miniatura_de(&mut tx, &admin, sem_imagem.id).await, None);

    // Revisão — conversa excluída não dá miniatura; conversa sem fluxo é
    // visível a quem vê conversas (regra do quadro).
    let excluida = repo
        .salvar(&mut tx, &admin, "5511960000003", Some("Conversa Excluida"))
        .await
        .unwrap();
    let sem_fluxo = repo
        .salvar(&mut tx, &admin, "5511960000004", Some("Sem Fluxo"))
        .await
        .unwrap();
    for (contato_id, chave) in [
        (excluida.id, "media/t/1/image/excluida"),
        (sem_fluxo.id, "media/t/1/image/sem-fluxo"),
    ] {
        let conversa = PostgresAtendimentoRepository
            .criar(&mut tx, &admin, contato_id, None, None, None)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO oraculo_mensagem
                 (tenant_id, atendimento_id, tipo, conteudo, remetente, arquivo_midia)
             VALUES ($1, $2, 'imagem', '', '5511960000099', $3)",
        )
        .bind(tenant.id)
        .bind(conversa.id)
        .bind(chave)
        .execute(&mut *tx)
        .await
        .unwrap();
        if contato_id == excluida.id {
            sqlx::query(
                "UPDATE oraculo_atendimento SET excluido_em = NOW()
                  WHERE tenant_id = $1 AND id = $2",
            )
            .bind(tenant.id)
            .bind(conversa.id)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
    }
    assert_eq!(miniatura_de(&mut tx, &admin, excluida.id).await, None);

    // A miniatura JPEG da F5, quando existe, ganha da imagem inteira.
    sqlx::query(
        "UPDATE oraculo_mensagem SET arquivo_miniatura = arquivo_midia || '-miniatura'
          WHERE tenant_id = $1 AND arquivo_midia = 'media/t/1/image/nova'",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap();

    // Só cadastro (`clientes:read`): lista sem miniatura.
    let so_cadastro = infrastructure_postgres::RequestContext {
        user_scopes: vec!["clientes:read".into()],
        flow_permissions: vec![fluxo_a.id],
        ..criar_contexto_teste(tenant.id)
    };
    assert_eq!(
        miniatura_de(&mut tx, &so_cadastro, com_imagem.id).await,
        None
    );

    // Atendente de outro fluxo: sem miniatura; do fluxo da conversa: com.
    let outro_fluxo = infrastructure_postgres::RequestContext {
        user_scopes: vec!["atendimentos:read".into()],
        flow_permissions: vec![fluxo_b.id],
        ..criar_contexto_teste(tenant.id)
    };
    assert_eq!(
        miniatura_de(&mut tx, &outro_fluxo, com_imagem.id).await,
        None
    );
    assert_eq!(
        miniatura_de(&mut tx, &outro_fluxo, sem_fluxo.id)
            .await
            .as_deref(),
        Some("media/t/1/image/sem-fluxo")
    );
    let mesmo_fluxo = infrastructure_postgres::RequestContext {
        user_scopes: vec!["atendimentos:read".into()],
        flow_permissions: vec![fluxo_a.id],
        ..criar_contexto_teste(tenant.id)
    };
    assert_eq!(
        miniatura_de(&mut tx, &mesmo_fluxo, com_imagem.id)
            .await
            .as_deref(),
        Some("media/t/1/image/nova-miniatura")
    );

    tx.rollback().await.unwrap();
}

/// A1 (plano 44) — `telefone_variante` (SQL, migration 0060) dá a mesma
/// outra forma que `domain_whatsapp::telefone::variantes`.
#[tokio::test]
async fn test_telefone_variante_sql_igual_ao_dominio() {
    let pool = obter_pool_teste().await;
    let casos = [
        "5588997141275",
        "558897141275",
        "5511987654321",
        "551198765432",
        "551133334444",
        "5511933334444",
        "5501987654321",
        "55119876543210",
        "14155550123",
        "abc",
        "",
    ];
    for t in casos {
        let sql: Option<String> = sqlx::query_scalar("SELECT telefone_variante($1)")
            .bind(t)
            .fetch_one(&pool)
            .await
            .unwrap();
        let dominio = domain_whatsapp::telefone::variantes(t).get(1).cloned();
        assert_eq!(sql, dominio, "variante divergente para o caso {t:?}");
    }
}

/// A1 (plano 44) — lista branca a partir do contato: simulação, adicionar e
/// retirar idempotentes, selo na lista, lote de IA que pula e conta, `ia_ativa`
/// preservado, vínculo da entrada órfã, permissão e RLS.
#[tokio::test]
async fn test_lista_branca_do_contato() {
    use infrastructure_postgres::atendimentos::atendimentos::{
        AtendimentoRepository, PostgresAtendimentoRepository,
    };
    use infrastructure_postgres::clientes::contatos::{definir_ia, ia_em_lote, DesfechoIaLote};
    use infrastructure_postgres::integracoes::whitelist::{
        definir_para_contato, EstadoListaBranca, PostgresWhiteListRepository, WhiteListRepository,
    };
    use infrastructure_postgres::operacional::departamentos::{
        DepartamentoRepository, PostgresDepartamentoRepository,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let lista = PostgresWhiteListRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant A1 Lista Branca").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let ana = repo
        .salvar(&mut tx, &ctx, "5511987650001", Some("Branca Ana"))
        .await
        .unwrap();
    definir_ia(&mut tx, &ctx, ana.id, true).await.unwrap();
    let bia = repo
        .salvar(&mut tx, &ctx, "5511987650002", Some("Branca Bia"))
        .await
        .unwrap();
    definir_ia(&mut tx, &ctx, bia.id, true).await.unwrap();

    let entradas_de = |contato_id: i32| {
        sqlx::query_as::<_, (bool,)>(
            "SELECT active FROM whatsapp_whitelist
              WHERE tenant_id = $1 AND contact_id = $2 AND excluido_em IS NULL",
        )
        .bind(tenant.id)
        .bind(contato_id)
    };

    // 1. Simulação: estado atual, nada muda.
    let sim = definir_para_contato(&mut tx, &ctx, ana.id, true, true)
        .await
        .unwrap();
    assert_eq!(
        sim,
        Some(EstadoListaBranca {
            na_lista: false,
            atendimentos_abertos: 0,
            alterado: false,
        })
    );
    assert!(!lista
        .esta_na_lista(&mut tx, &ctx, "5511987650001")
        .await
        .unwrap());

    // 2. Adicionar: a ingestão passa a descartar, com e sem o nono dígito.
    let add = definir_para_contato(&mut tx, &ctx, ana.id, true, false)
        .await
        .unwrap()
        .unwrap();
    assert!(add.na_lista && add.alterado);
    assert!(lista
        .esta_na_lista(&mut tx, &ctx, "5511987650001")
        .await
        .unwrap());
    assert!(lista
        .esta_na_lista(&mut tx, &ctx, "551187650001")
        .await
        .unwrap());
    // Idempotente.
    let de_novo = definir_para_contato(&mut tx, &ctx, ana.id, true, false)
        .await
        .unwrap()
        .unwrap();
    assert!(de_novo.na_lista && !de_novo.alterado);

    // 3. Selo na lista de contatos.
    let linhas = repo
        .listar_por_tenant(&mut tx, &ctx, Some("Branca"), 100)
        .await
        .unwrap();
    let selo = |id: i32| linhas.iter().find(|c| c.id == id).unwrap().na_lista_branca;
    assert!(selo(ana.id));
    assert!(!selo(bia.id));

    // 4. Lote de IA: pula quem está na lista e conta à parte.
    let sim = ia_em_lote(&mut tx, &ctx, Some("Branca"), false, true, None, 5_000)
        .await
        .unwrap();
    let DesfechoIaLote::Simulado(c) = sim else {
        panic!("esperava simulação, veio {sim:?}");
    };
    assert_eq!(c.na_lista_branca, 1);
    assert_eq!(c.a_alterar, 1);
    assert_eq!(
        c.total_no_filtro,
        c.a_alterar + c.ja_no_estado + c.na_lista_branca
    );
    let apl = ia_em_lote(
        &mut tx,
        &ctx,
        Some("Branca"),
        false,
        false,
        Some(c.a_alterar),
        5_000,
    )
    .await
    .unwrap();
    assert!(
        matches!(apl, DesfechoIaLote::Aplicado { ref alterados, .. } if alterados == &vec![bia.id])
    );
    assert_eq!(ia_de(&mut tx, &ctx, ana.id).await, Some(true));
    assert_eq!(ia_de(&mut tx, &ctx, bia.id).await, Some(false));

    // 5. Retirar: desativa sem apagar, e o contato volta com a IA de antes.
    let rem = definir_para_contato(&mut tx, &ctx, ana.id, false, false)
        .await
        .unwrap()
        .unwrap();
    assert!(!rem.na_lista && rem.alterado);
    assert!(!lista
        .esta_na_lista(&mut tx, &ctx, "5511987650001")
        .await
        .unwrap());
    assert_eq!(ia_de(&mut tx, &ctx, ana.id).await, Some(true));
    let entradas = entradas_de(ana.id).fetch_all(&mut *tx).await.unwrap();
    assert_eq!(entradas, vec![(false,)], "a entrada fica, desativada");
    // Readicionar reativa a mesma entrada, sem duplicar.
    definir_para_contato(&mut tx, &ctx, ana.id, true, false)
        .await
        .unwrap();
    let entradas = entradas_de(ana.id).fetch_all(&mut *tx).await.unwrap();
    assert_eq!(entradas, vec![(true,)]);

    // 6. Selo pelo telefone: entrada sem contato, na outra forma do número.
    sqlx::query(
        "INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number)
         VALUES ($1, 'Avulso', '551187650002')",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    let linhas = repo
        .listar_por_tenant(&mut tx, &ctx, Some("Branca"), 100)
        .await
        .unwrap();
    assert!(
        linhas
            .iter()
            .find(|c| c.id == bia.id)
            .unwrap()
            .na_lista_branca
    );
    // Retirar pelo contato desativa também a entrada que casa pelo telefone.
    definir_para_contato(&mut tx, &ctx, bia.id, false, false)
        .await
        .unwrap();
    assert!(!lista
        .esta_na_lista(&mut tx, &ctx, "5511987650002")
        .await
        .unwrap());

    // 7. `criar` (tela de ignorados) vincula o contato pelo telefone.
    let carla = repo
        .salvar(&mut tx, &ctx, "5511987650003", Some("Branca Carla"))
        .await
        .unwrap();
    let entrada = lista
        .criar(&mut tx, &ctx, "Carla", "551187650003", None)
        .await
        .unwrap();
    assert_eq!(entrada.contact_id, Some(carla.id));

    // 8. `criar_manual` vincula a entrada órfã do mesmo telefone.
    sqlx::query(
        "INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number)
         VALUES ($1, 'Futuro', '551187650004')",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    let dani = repo
        .criar_manual(&mut tx, &ctx, "5511987650004", Some("Branca Dani"), None)
        .await
        .unwrap();
    let vinculo: Option<i32> = sqlx::query_scalar(
        "SELECT contact_id FROM whatsapp_whitelist
          WHERE tenant_id = $1 AND phone_number = '551187650004'",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(vinculo, Some(dani.id));

    // 9. Atendimentos abertos aparecem na simulação.
    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &ctx, "Suporte A1", None)
        .await
        .unwrap();
    PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, bia.id, Some(depto.id), None, None)
        .await
        .unwrap();
    let sim = definir_para_contato(&mut tx, &ctx, bia.id, true, true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sim.atendimentos_abertos, 1);

    // 10. Sem `operacional:admin`/`tenant:admin` é recusado.
    let editor = infrastructure_postgres::RequestContext {
        user_scopes: vec!["clientes:write".into()],
        ..criar_contexto_teste(tenant.id)
    };
    assert!(definir_para_contato(&mut tx, &editor, ana.id, false, false)
        .await
        .is_err());

    // 11. RLS: o tenant B não enxerga nem altera o contato do A.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant A1 B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert_eq!(
        definir_para_contato(&mut tx, &ctx_b, ana.id, false, false)
            .await
            .unwrap(),
        None
    );
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    assert!(lista
        .esta_na_lista(&mut tx, &ctx, "5511987650001")
        .await
        .unwrap());

    tx.rollback().await.unwrap();
}

/// Foto na tela "Não atender": cada entrada da lista traz a foto do contato
/// dela — o ligado por `contact_id` ou, sem vínculo, o do mesmo telefone em
/// qualquer forma (com ou sem o nono dígito). Entrada sem contato vem sem foto.
#[tokio::test]
async fn test_lista_de_ignorados_traz_a_foto_do_contato() {
    use infrastructure_postgres::integracoes::whitelist::{
        PostgresWhiteListRepository, WhiteListRepository,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let lista = PostgresWhiteListRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Foto Ignorados").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let ligado = repo
        .salvar(&mut tx, &ctx, "5511987651001", Some("Foto Ligado"))
        .await
        .unwrap();
    let pelo_telefone = repo
        .salvar(&mut tx, &ctx, "5511987651002", Some("Foto Telefone"))
        .await
        .unwrap();
    for (id, chave) in [
        (ligado.id, "contatos/1/avatar-ligado.jpg"),
        (pelo_telefone.id, "contatos/2/avatar-telefone.jpg"),
    ] {
        sqlx::query(
            "UPDATE oraculo_contato SET foto_perfil = $3, foto_verificada_em = NOW()
              WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant.id)
        .bind(id)
        .bind(chave)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    // Ligada pelo contato; sem vínculo, na outra forma do número; e uma avulsa.
    lista
        .criar(&mut tx, &ctx, "Ligado", "5511987651001", Some(ligado.id))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number)
         VALUES ($1, 'Pelo telefone', '551187651002'), ($1, 'Avulso', '5511987651003')",
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap();

    let itens = lista.listar_todas(&mut tx, &ctx).await.unwrap();
    let de = |nome: &str| {
        itens
            .iter()
            .find(|i| i.entrada.name == nome)
            .cloned()
            .unwrap()
    };
    let a = de("Ligado");
    assert_eq!(a.foto_contato_id, Some(ligado.id));
    assert_eq!(
        a.foto_perfil.as_deref(),
        Some("contatos/1/avatar-ligado.jpg")
    );
    assert!(a.foto_verificada_em.is_some());
    let b = de("Pelo telefone");
    assert_eq!(b.foto_contato_id, Some(pelo_telefone.id));
    assert_eq!(
        b.foto_perfil.as_deref(),
        Some("contatos/2/avatar-telefone.jpg")
    );
    let c = de("Avulso");
    assert_eq!(c.foto_contato_id, None);
    assert_eq!(c.foto_perfil, None);

    // O JSON que vai ao `runtime_api` mantém os campos da entrada no topo.
    let json = serde_json::to_value(&a).unwrap();
    assert_eq!(json["phone_number"], "5511987651001");
    assert_eq!(json["foto_perfil"], "contatos/1/avatar-ligado.jpg");

    tx.rollback().await.unwrap();
}

/// A1 (plano 44) — backfill da migration 0060: a mesma consulta, rodada
/// sobre dados de teste, vincula a entrada órfã quando há um contato só para
/// o telefone (ou a variante). A duplicata viva, que ficava com `NULL`, não se
/// cria mais (índice da 0073); o salto em `tests/migracoes` cobre a antiga.
#[tokio::test]
async fn test_backfill_do_contato_da_lista_branca() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant A1 Backfill").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let unico = repo
        .salvar(&mut tx, &ctx, "5511987650101", Some("Único"))
        .await
        .unwrap();
    for t in ["551187650101", "5511987650102"] {
        sqlx::query(
            "INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number) VALUES ($1, 'x', $2)",
        )
        .bind(tenant.id)
        .bind(t)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    // O mesmo UPDATE da migration 0060, restrito ao tenant do teste.
    sqlx::query(
        r#"UPDATE whatsapp_whitelist w
              SET contact_id = m.contato_id
             FROM (
                   SELECT e.id AS entrada_id, MIN(c.id) AS contato_id
                     FROM whatsapp_whitelist e
                     JOIN oraculo_contato c
                       ON c.tenant_id = e.tenant_id
                      AND c.excluido_em IS NULL
                      AND (c.telefone = e.phone_number
                           OR c.telefone = telefone_variante(e.phone_number))
                    WHERE e.contact_id IS NULL AND e.tenant_id = $1
                    GROUP BY e.id
                   HAVING COUNT(DISTINCT c.id) = 1
                  ) m
            WHERE w.id = m.entrada_id
              AND w.contact_id IS NULL"#,
    )
    .bind(tenant.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    let vinculo = |telefone: &'static str| {
        sqlx::query_scalar::<_, Option<i32>>(
            "SELECT contact_id FROM whatsapp_whitelist WHERE tenant_id = $1 AND phone_number = $2",
        )
        .bind(tenant.id)
        .bind(telefone)
    };
    assert_eq!(
        vinculo("551187650101").fetch_one(&mut *tx).await.unwrap(),
        Some(unico.id)
    );
    assert_eq!(
        vinculo("5511987650102").fetch_one(&mut *tx).await.unwrap(),
        None,
        "sem contato o vínculo fica vazio"
    );

    tx.rollback().await.unwrap();
}

/// F0 (plano 47) — editar só o nome não toca cargo, segmento nem observações;
/// campo em branco de propósito limpa só aquele campo.
#[tokio::test]
async fn test_edicao_do_contato_nao_apaga_o_que_nao_veio() {
    use infrastructure_postgres::clientes::contatos::EdicaoContato;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F0 Edição").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let id = repo
        .salvar(&mut tx, &ctx, "5511988880001", Some("Ana"))
        .await
        .unwrap()
        .id;

    let ficha = EdicaoContato {
        cargo: Some("Compras".into()),
        segmento: Some("Gráfica".into()),
        observacoes: Some("Prefere e-mail".into()),
        ..Default::default()
    };
    assert!(repo.atualizar(&mut tx, &ctx, id, ficha).await.unwrap());

    let pela_lista = EdicaoContato {
        nome_contato: Some("Ana Exemplo".into()),
        ..Default::default()
    };
    assert!(repo.atualizar(&mut tx, &ctx, id, pela_lista).await.unwrap());
    let c = repo
        .buscar_por_id(&mut tx, &ctx, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(c.nome_contato.as_deref(), Some("Ana Exemplo"));
    assert_eq!(c.cargo.as_deref(), Some("Compras"));
    assert_eq!(c.segmento.as_deref(), Some("Gráfica"));
    assert_eq!(c.observacoes.as_deref(), Some("Prefere e-mail"));

    let limpar = EdicaoContato {
        observacoes: Some(String::new()),
        ..Default::default()
    };
    assert!(repo.atualizar(&mut tx, &ctx, id, limpar).await.unwrap());
    let c = repo
        .buscar_por_id(&mut tx, &ctx, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(c.observacoes.as_deref(), Some(""));
    assert_eq!(c.cargo.as_deref(), Some("Compras"));

    tx.rollback().await.unwrap();
}

/// D1 (plano 44) — o motor de importação contra o banco real: cada linha da
/// tabela B-D3, dois passos com `esperado`, opção de não renomear clientes,
/// lote vazio, teto em cliques sucessivos, histórico de nome, desfazer
/// (só os criados elegíveis, nunca o nome, prazo de 30 dias), RLS e permissão.
#[tokio::test]
async fn test_importacao_de_contatos() {
    use domain_contatos::classificar::Contagens;
    use domain_contatos::ItemDeAgenda;
    use infrastructure_postgres::atendimentos::atendimentos::{
        AtendimentoRepository, PostgresAtendimentoRepository,
    };
    use infrastructure_postgres::clientes::clientes::{self as repo_cliente, DadosCliente};
    use infrastructure_postgres::clientes::contatos::{definir_ia, EdicaoContato};
    use infrastructure_postgres::clientes::importacao::{
        aplicar_itens, desfazer, listar, DesfechoDesfazer, DesfechoImportacao, FonteDoLote,
        PedidoDeImportacao,
    };
    use infrastructure_postgres::integracoes::whitelist::definir_para_contato;
    use infrastructure_postgres::operacional::departamentos::{
        DepartamentoRepository, PostgresDepartamentoRepository,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant D1 Importação").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // Base: Ana (ligada a cliente, IA ligada), Bia (inativa), Caio
    // (excluído) e Dora (na lista branca).
    let ana = repo
        .salvar(&mut tx, &ctx, "5511987660001", Some("Ana"))
        .await
        .unwrap();
    definir_ia(&mut tx, &ctx, ana.id, true).await.unwrap();
    let cliente = repo_cliente::criar_cliente(
        &mut tx,
        &ctx,
        &DadosCliente {
            nome_fantasia: "Cliente D1".into(),
            tipo: Some("pj".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    repo_cliente::vincular_contato(&mut tx, &ctx, cliente, ana.id, true)
        .await
        .unwrap();
    let bia = repo
        .salvar(&mut tx, &ctx, "5511987660002", Some("Bia"))
        .await
        .unwrap();
    repo.desativar(&mut tx, &ctx, bia.id, false).await.unwrap();
    let caio = repo
        .salvar(&mut tx, &ctx, "5511987660003", Some("Caio"))
        .await
        .unwrap();
    sqlx::query("UPDATE oraculo_contato SET excluido_em = NOW() WHERE tenant_id = $1 AND id = $2")
        .bind(tenant.id)
        .bind(caio.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let dora = repo
        .salvar(&mut tx, &ctx, "5511987660004", Some("Dora"))
        .await
        .unwrap();
    definir_para_contato(&mut tx, &ctx, dora.id, true, false)
        .await
        .unwrap();

    let item = |t: &str, n: &str| ItemDeAgenda::de_um_numero(t.into(), n.into());
    let itens = vec![
        item("551187660001", "Ana Paula"),  // 5: renomeia pela variante
        item("5511987660002", "Bia"),       // 4: mesmo nome
        item("5511987660003", "Caio"),      // 7: excluído não volta
        item("5511987660004", "Dora Nova"), // 3: lista branca
        item("5511987660005", "Edu"),       // 8: novo
        item("5511987660006", ""),          // 8: novo sem nome
    ];
    let fonte = FonteDoLote::Arquivo {
        formato: "csv".into(),
        conteudo_sha256: "a".repeat(64),
    };
    let pedido = |simulacao: bool, esperado: Option<i64>, nao_renomear: bool| PedidoDeImportacao {
        ia_ativa: false,
        nao_renomear_de_clientes: nao_renomear,
        simulacao,
        esperado,
        teto: 5_000,
        contagens_da_fonte: Contagens {
            sem_telefone: 2,
            duplicados: 1,
            ..Default::default()
        },
    };

    // 1. Prévia: uma contagem por linha da tabela.
    let sim = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(true, None, false))
        .await
        .unwrap();
    let DesfechoImportacao::Simulado(c) = sim else {
        panic!("esperava prévia, veio {sim:?}");
    };
    assert_eq!(c.novos, 2);
    assert_eq!(c.nomes_a_atualizar, 1);
    assert_eq!(c.sem_alteracao, 1);
    assert_eq!(c.excluidos_antes, 1);
    assert_eq!(c.na_lista_branca, 1);
    assert_eq!(c.nomes_de_clientes_a_atualizar, 1);
    assert_eq!(c.sem_telefone, 2);
    assert_eq!(c.duplicados, 1);
    assert_eq!(c.a_aplicar(), 3);

    // 2. Mudar a opção muda o `esperado`: confirmar com o número antigo não
    //    grava nada.
    let div = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(false, Some(3), true))
        .await
        .unwrap();
    assert!(matches!(div, DesfechoImportacao::Divergente(c) if c.a_aplicar() == 2));
    assert_eq!(
        repo.buscar_por_id(&mut tx, &ctx, ana.id)
            .await
            .unwrap()
            .unwrap()
            .nome_contato
            .as_deref(),
        Some("Ana")
    );

    // 3. Confirmação.
    let apl = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(false, Some(3), false))
        .await
        .unwrap();
    let DesfechoImportacao::Aplicado {
        importacao_id: lote,
        criados,
        renomeados,
        ..
    } = apl
    else {
        panic!("esperava aplicado, veio {apl:?}");
    };
    assert_eq!((criados, renomeados), (2, 1));
    // Ana: só o nome mudou; IA, ativo e vínculo intactos; sem importacao_id.
    let (nome, ia, ativo, importacao_da_ana): (Option<String>, bool, bool, Option<i32>) =
        sqlx::query_as(
            "SELECT nome_contato, ia_ativa, ativo, importacao_id FROM oraculo_contato
              WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant.id)
        .bind(ana.id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(nome.as_deref(), Some("Ana Paula"));
    assert!(ia && ativo);
    assert_eq!(importacao_da_ana, None);
    let historico: (Option<String>, Option<String>, String, Option<i32>) = sqlx::query_as(
        "SELECT nome_anterior, nome_novo, origem, importacao_id FROM contato_nome_historico
          WHERE tenant_id = $1 AND contato_id = $2",
    )
    .bind(tenant.id)
    .bind(ana.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        historico,
        (
            Some("Ana".into()),
            Some("Ana Paula".into()),
            "arquivo".into(),
            Some(lote)
        )
    );
    // Novos: origem, lote e IA desligada.
    let novos: Vec<(String, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT telefone, nome_contato, origem, ia_ativa FROM oraculo_contato
          WHERE tenant_id = $1 AND importacao_id = $2 ORDER BY telefone",
    )
    .bind(tenant.id)
    .bind(lote)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        novos,
        vec![
            (
                "5511987660005".into(),
                Some("Edu".into()),
                "arquivo".into(),
                false
            ),
            ("5511987660006".into(), None, "arquivo".into(), false),
        ]
    );
    // Excluído não voltou; lista branca intacta.
    let vivos_caio: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oraculo_contato
          WHERE tenant_id = $1 AND telefone = '5511987660003' AND excluido_em IS NULL",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(vivos_caio, 0);
    assert_eq!(
        repo.buscar_por_id(&mut tx, &ctx, dora.id)
            .await
            .unwrap()
            .unwrap()
            .nome_contato
            .as_deref(),
        Some("Dora")
    );

    // 4. De novo: nada a mudar, e a confirmação com zero grava lote vazio.
    let sim = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(true, None, false))
        .await
        .unwrap();
    assert!(
        matches!(sim, DesfechoImportacao::Simulado(c) if c.a_aplicar() == 0 && c.sem_alteracao == 4)
    );
    let vazio = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(false, Some(0), false))
        .await
        .unwrap();
    let DesfechoImportacao::Aplicado {
        importacao_id: lote_vazio,
        criados: 0,
        renomeados: 0,
        ..
    } = vazio
    else {
        panic!("esperava lote vazio, veio {vazio:?}");
    };

    // 5. Lista de lotes: o vazio não tem o que desfazer.
    let lotes = listar(&mut tx, &ctx, 10).await.unwrap();
    assert_eq!(lotes.len(), 2);
    assert_eq!(lotes[0].id, lote_vazio);
    assert!(!lotes[0].pode_desfazer);
    assert_eq!(lotes[1].id, lote);
    assert_eq!((lotes[1].criados, lotes[1].removiveis), (2, 2));
    assert!(lotes[1].pode_desfazer);

    // 6. Desfazer: o novo que já conversou fica; o nome da Ana não volta.
    let edu: i32 = sqlx::query_scalar(
        "SELECT id FROM oraculo_contato WHERE tenant_id = $1 AND telefone = '5511987660005'",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &ctx, "Suporte D1", None)
        .await
        .unwrap();
    PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, edu, Some(depto.id), None, None)
        .await
        .unwrap();
    assert_eq!(
        desfazer(&mut tx, &ctx, lote).await.unwrap(),
        DesfechoDesfazer::Desfeita {
            removidos: 1,
            mantidos: 1,
            numeros_removidos: 0
        }
    );
    assert_eq!(
        repo.buscar_por_id(&mut tx, &ctx, ana.id)
            .await
            .unwrap()
            .unwrap()
            .nome_contato
            .as_deref(),
        Some("Ana Paula")
    );
    assert_eq!(
        desfazer(&mut tx, &ctx, lote).await.unwrap(),
        DesfechoDesfazer::JaDesfeita
    );
    assert_eq!(
        desfazer(&mut tx, &ctx, lote_vazio).await.unwrap(),
        DesfechoDesfazer::NadaADesfazer
    );

    // 7. Teto: aplica o primeiro pelo telefone; o clique seguinte, o resto.
    let dois = vec![item("5511987660008", "Gil"), item("5511987660007", "Fabi")];
    let com_teto = |simulacao: bool, esperado: Option<i64>| PedidoDeImportacao {
        teto: 1,
        ..pedido(simulacao, esperado, false)
    };
    let sim = aplicar_itens(&mut tx, &ctx, &fonte, &dois, com_teto(true, None))
        .await
        .unwrap();
    assert!(matches!(sim, DesfechoImportacao::Simulado(c) if c.novos == 2 && c.acima_do_teto == 1));
    aplicar_itens(&mut tx, &ctx, &fonte, &dois, com_teto(false, Some(1)))
        .await
        .unwrap();
    let fabi: Option<i32> = sqlx::query_scalar(
        "SELECT id FROM oraculo_contato WHERE tenant_id = $1 AND telefone = '5511987660007'",
    )
    .bind(tenant.id)
    .fetch_optional(&mut *tx)
    .await
    .unwrap();
    assert!(fabi.is_some(), "o menor telefone entra primeiro");
    let sim = aplicar_itens(&mut tx, &ctx, &fonte, &dois, com_teto(true, None))
        .await
        .unwrap();
    assert!(matches!(sim, DesfechoImportacao::Simulado(c) if c.novos == 1 && c.acima_do_teto == 0));
    let apl = aplicar_itens(&mut tx, &ctx, &fonte, &dois, com_teto(false, Some(1)))
        .await
        .unwrap();
    let DesfechoImportacao::Aplicado {
        importacao_id: lote_gil,
        ..
    } = apl
    else {
        panic!("esperava aplicado, veio {apl:?}");
    };

    // 8. Fora do prazo de 30 dias.
    sqlx::query(
        "UPDATE contato_importacao SET criado_em = NOW() - INTERVAL '31 days'
          WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant.id)
    .bind(lote_gil)
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        desfazer(&mut tx, &ctx, lote_gil).await.unwrap(),
        DesfechoDesfazer::ForaDoPrazo
    );

    // 9. Renomear à mão também vai para o histórico (origem manual); o
    //    cadastro manual grava a origem `manual`.
    repo.atualizar(
        &mut tx,
        &ctx,
        bia.id,
        EdicaoContato {
            nome_contato: Some("Bia Souza".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let origem_manual: String = sqlx::query_scalar(
        "SELECT origem FROM contato_nome_historico WHERE tenant_id = $1 AND contato_id = $2",
    )
    .bind(tenant.id)
    .bind(bia.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(origem_manual, "manual");
    let manual = repo
        .criar_manual(&mut tx, &ctx, "5511987660009", Some("Hugo"), None)
        .await
        .unwrap();
    let origem: Option<String> =
        sqlx::query_scalar("SELECT origem FROM oraculo_contato WHERE tenant_id = $1 AND id = $2")
            .bind(tenant.id)
            .bind(manual.id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(origem.as_deref(), Some("manual"));
    let origem_mensagem: Option<String> =
        sqlx::query_scalar("SELECT origem FROM oraculo_contato WHERE tenant_id = $1 AND id = $2")
            .bind(tenant.id)
            .bind(ana.id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(origem_mensagem.as_deref(), Some("mensagem"));

    // 10. Sem `operacional:admin`/`tenant:admin` é recusado.
    let editor = infrastructure_postgres::RequestContext {
        user_scopes: vec!["clientes:write".into()],
        ..criar_contexto_teste(tenant.id)
    };
    assert!(
        aplicar_itens(&mut tx, &editor, &fonte, &itens, pedido(true, None, false))
            .await
            .is_err()
    );

    // 11. RLS: o tenant B não vê nem desfaz o lote do A.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant D1 B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert!(listar(&mut tx, &ctx_b, 10).await.unwrap().is_empty());
    assert_eq!(
        desfazer(&mut tx, &ctx_b, lote_vazio).await.unwrap(),
        DesfechoDesfazer::NaoEncontrado
    );

    tx.rollback().await.unwrap();
}

/// F4b (plano 47) — cartão com vários números: contato novo com todos e os
/// rótulos, número novo entra no contato conhecido, cartão de dois contatos não
/// mexe em nenhum, reimportar não muda nada, o banco recusa o número gravado no
/// meio do lote, o desfazer tira só o que pode, e o isolamento entre tenants.
#[tokio::test]
async fn test_importacao_de_cartoes_com_varios_numeros() {
    use domain_contatos::{ItemDeAgenda, NumeroDeAgenda};
    use infrastructure_postgres::clientes::contato_numeros;
    use infrastructure_postgres::clientes::importacao::{
        aplicar_itens, desfazer, listar, DesfechoDesfazer, DesfechoImportacao, FonteDoLote,
        PedidoDeImportacao,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant F4b B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    // O mesmo número existe em outro tenant: não pode influenciar o lote.
    let de_b = repo
        .salvar(&mut tx, &ctx_b, "5511987670001", Some("Ana de B"))
        .await
        .unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F4b").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let bia = repo
        .salvar(&mut tx, &ctx, "5511987670010", Some("Bia"))
        .await
        .unwrap();
    let caio = repo
        .salvar(&mut tx, &ctx, "5511987670020", Some("Caio"))
        .await
        .unwrap();
    let caio_dois = repo
        .salvar(&mut tx, &ctx, "5511987670021", Some("Caio Trabalho"))
        .await
        .unwrap();

    let cartao = |nome: &str, numeros: &[(&str, &'static str, bool)]| ItemDeAgenda {
        nome: nome.into(),
        numeros: numeros
            .iter()
            .map(|(t, rotulo, preferido)| NumeroDeAgenda {
                telefone: t.to_string(),
                rotulo,
                preferido: *preferido,
            })
            .collect(),
    };
    let itens = vec![
        cartao(
            "Ana Exemplo",
            &[
                ("551133670003", "casa", false),
                ("5511987670001", "celular", false),
                ("5511987670002", "trabalho", true),
            ],
        ),
        // Bia veio sem o nono dígito, com dois números novos.
        cartao(
            "Bia",
            &[
                ("551187670010", "celular", false),
                ("5511987670011", "trabalho", false),
                ("551133670012", "casa", false),
            ],
        ),
        cartao(
            "Caio Unido",
            &[
                ("5511987670020", "celular", false),
                ("5511987670021", "trabalho", false),
                ("5511987670022", "casa", false),
            ],
        ),
    ];
    let fonte = FonteDoLote::Arquivo {
        formato: "vcf".into(),
        conteudo_sha256: "c".repeat(64),
    };
    let pedido = |esperado: Option<i64>| PedidoDeImportacao {
        simulacao: esperado.is_none(),
        esperado,
        teto: 5_000,
        ..Default::default()
    };

    let sim = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(None))
        .await
        .unwrap();
    let DesfechoImportacao::Simulado(c) = sim else {
        panic!("esperava prévia, veio {sim:?}");
    };
    assert_eq!(
        (c.novos, c.numeros_a_acrescentar, c.a_revisar, c.a_aplicar()),
        (1, 2, 1, 3)
    );
    let apl = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(Some(3)))
        .await
        .unwrap();
    let DesfechoImportacao::Aplicado {
        importacao_id: lote,
        criados: 1,
        renomeados: 0,
        numeros: 2,
        ..
    } = apl
    else {
        panic!("esperava aplicado, veio {apl:?}");
    };

    // Ana: um contato, três números, rótulos certos e o preferido na frente.
    let ana: i32 = sqlx::query_scalar(
        "SELECT id FROM oraculo_contato
          WHERE tenant_id = $1 AND importacao_id = $2 AND telefone = '5511987670002'",
    )
    .bind(tenant.id)
    .bind(lote)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let da_ana: Vec<(String, String, bool)> = contato_numeros::listar(&mut tx, &ctx, ana)
        .await
        .unwrap()
        .into_iter()
        .map(|n| (n.telefone, n.rotulo, n.principal))
        .collect();
    assert_eq!(da_ana.len(), 3);
    assert_eq!(da_ana[0], ("5511987670002".into(), "trabalho".into(), true));
    assert!(da_ana.contains(&("551133670003".into(), "casa".into(), false)));
    assert!(da_ana.contains(&("5511987670001".into(), "celular".into(), false)));
    assert_eq!(
        contato_numeros::listar(&mut tx, &ctx, bia.id)
            .await
            .unwrap()
            .len(),
        3
    );
    for c in [caio.id, caio_dois.id] {
        let n = contato_numeros::listar(&mut tx, &ctx, c).await.unwrap();
        assert_eq!(n.len(), 1, "cartão de dois contatos não altera nenhum");
    }

    // De novo: nada a mudar.
    let sim = aplicar_itens(&mut tx, &ctx, &fonte, &itens, pedido(None))
        .await
        .unwrap();
    assert!(
        matches!(sim, DesfechoImportacao::Simulado(c) if c.a_aplicar() == 0 && c.a_revisar == 1)
    );

    // Um dos números novos da Bia já conversa: o desfazer o deixa.
    sqlx::query(
        "INSERT INTO oraculo_atendimento (tenant_id, contato_id, status, telefone_conversa)
         VALUES ($1, $2, 'resolvido', '5511987670011')",
    )
    .bind(tenant.id)
    .bind(bia.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    let lotes = listar(&mut tx, &ctx, 10).await.unwrap();
    assert_eq!(
        (
            lotes[0].removiveis,
            lotes[0].numeros,
            lotes[0].numeros_removiveis
        ),
        (1, 2, 1)
    );

    // Outro tenant não desfaz nem altera nada daqui.
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    assert_eq!(
        desfazer(&mut tx, &ctx_b, lote).await.unwrap(),
        DesfechoDesfazer::NaoEncontrado
    );
    assert_eq!(
        contato_numeros::listar(&mut tx, &ctx_b, de_b.id)
            .await
            .unwrap()
            .len(),
        1
    );
    configurar_tenant_transacao(&mut tx, tenant.id).await;

    assert_eq!(
        desfazer(&mut tx, &ctx, lote).await.unwrap(),
        DesfechoDesfazer::Desfeita {
            removidos: 1,
            mantidos: 0,
            numeros_removidos: 1
        }
    );
    let da_bia: Vec<String> = contato_numeros::listar(&mut tx, &ctx, bia.id)
        .await
        .unwrap()
        .into_iter()
        .map(|n| n.telefone)
        .collect();
    assert_eq!(da_bia, vec!["5511987670010", "5511987670011"]);

    tx.rollback().await.unwrap();
}

/// B2 (plano 44) — a pergunta da agenda no pareamento: estado por conexão, a
/// primeira resposta vale, a sincronização deixa de estar pendente depois do
/// primeiro lote da agenda (mesmo vazio), e RLS.
#[tokio::test]
async fn test_pergunta_da_agenda_e_sincronizacao_pendente() {
    use domain_contatos::ItemDeAgenda;
    use infrastructure_postgres::clientes::importacao::{
        aplicar_itens, DesfechoImportacao, FonteDoLote, PedidoDeImportacao,
    };
    use infrastructure_postgres::integracoes::agenda::{estado_das_conexoes, responder_pergunta};

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant B2 Agenda").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let conexao: i32 = sqlx::query_scalar(
        "INSERT INTO whatsapp_instance (tenant_id, name, api_key, provider, connection_state)
         VALUES ($1, 'conexao-b2', '{}'::jsonb, 'evolution', 'connected') RETURNING id",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();

    // 1. Conexão nova: ainda não perguntada.
    let estado = estado_das_conexoes(&mut tx, &ctx, Some(conexao))
        .await
        .unwrap();
    assert_eq!(estado.len(), 1);
    assert_eq!(estado[0].resposta, None);
    assert_eq!(estado[0].provider, "evolution");
    assert!(!estado[0].sincronizada);

    // 2. A primeira resposta vale; a segunda não muda nada.
    assert_eq!(
        responder_pergunta(&mut tx, &ctx, conexao, true)
            .await
            .unwrap(),
        Some(true)
    );
    assert_eq!(
        responder_pergunta(&mut tx, &ctx, conexao, false)
            .await
            .unwrap(),
        Some(false)
    );
    let estado = estado_das_conexoes(&mut tx, &ctx, None).await.unwrap();
    assert_eq!(estado[0].resposta, Some(true));
    assert!(!estado[0].sincronizada);

    // 3. Um lote da agenda desta conexão, mesmo vazio, tira a pendência.
    let fonte = FonteDoLote::Agenda {
        instance_id: conexao,
        gatilho: "pareamento".into(),
    };
    let sem_itens: Vec<ItemDeAgenda> = Vec::new();
    let lote = aplicar_itens(
        &mut tx,
        &ctx,
        &fonte,
        &sem_itens,
        PedidoDeImportacao {
            esperado: Some(0),
            teto: 5_000,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        lote,
        DesfechoImportacao::Aplicado { criados: 0, .. }
    ));
    let gatilho: String = sqlx::query_scalar(
        "SELECT gatilho FROM contato_importacao WHERE tenant_id = $1 AND instance_id = $2",
    )
    .bind(tenant.id)
    .bind(conexao)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(gatilho, "pareamento");
    let estado = estado_das_conexoes(&mut tx, &ctx, Some(conexao))
        .await
        .unwrap();
    assert!(estado[0].sincronizada);

    // 4. Quem só lê não responde; tenant B não enxerga a conexão do A.
    let leitor = infrastructure_postgres::RequestContext {
        user_scopes: vec!["operacional:read".into()],
        ..criar_contexto_teste(tenant.id)
    };
    assert!(responder_pergunta(&mut tx, &leitor, conexao, true)
        .await
        .is_err());
    assert_eq!(
        estado_das_conexoes(&mut tx, &leitor, None)
            .await
            .unwrap()
            .len(),
        1
    );
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant B2 B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert_eq!(
        responder_pergunta(&mut tx, &ctx_b, conexao, true)
            .await
            .unwrap(),
        None
    );
    assert!(estado_das_conexoes(&mut tx, &ctx_b, None)
        .await
        .unwrap()
        .is_empty());

    tx.rollback().await.unwrap();
}

/// Trava do telefone canônico (17/12/2026): o repositório recusa telefone
/// fora da forma canônica com erro claro (sem gravar), o banco recusa pelo
/// CHECK o que escapar, e as funções SQL da limpeza dão a mesma resposta que
/// `domain_whatsapp::telefone`. Casos reais da dev, sem dado pessoal.
#[tokio::test]
async fn test_trava_do_telefone_canonico() {
    use infrastructure_postgres::integracoes::whitelist::{
        PostgresWhiteListRepository, WhiteListRepository,
    };
    use infrastructure_postgres::DbError;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let repo = PostgresContatoRepository;
    let lista = PostgresWhiteListRepository;
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Trava Telefone").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // 1. Repositório: sufixo de aparelho, JID, máscara e vazio são recusados.
    for bruto in [
        "558899212422:66",
        "558899212422.0:3@s.whatsapp.net",
        "+5588999212422",
        "",
    ] {
        let r = repo.salvar(&mut tx, &ctx, bruto, Some("Trava")).await;
        assert!(
            matches!(r, Err(DbError::TelefoneInvalido(_))),
            "salvar aceitou {bruto:?}"
        );
        let r = repo.criar_manual(&mut tx, &ctx, bruto, None, None).await;
        assert!(
            matches!(r, Err(DbError::TelefoneInvalido(_))),
            "criar_manual"
        );
        let r = lista.criar(&mut tx, &ctx, "x", bruto, None).await;
        assert!(matches!(r, Err(DbError::TelefoneInvalido(_))), "lista");
    }
    // A mensagem do erro não traz o número.
    let erro = repo
        .salvar(&mut tx, &ctx, "558899212422:66", None)
        .await
        .unwrap_err();
    assert!(!erro.to_string().contains("5588"));

    // 2. O canônico passa; a outra forma do nono dígito cai no mesmo contato.
    let sem_nove = repo
        .salvar(&mut tx, &ctx, "558899212422", Some("Trava"))
        .await
        .unwrap();
    let com_nove = repo
        .salvar(&mut tx, &ctx, "5588999212422", None)
        .await
        .unwrap();
    assert_eq!(sem_nove.id, com_nove.id);
    // Editar o telefone também passa pela trava.
    let edicao = infrastructure_postgres::clientes::contatos::EdicaoContato {
        telefone: Some("558899212422:66".into()),
        ..Default::default()
    };
    assert!(matches!(
        repo.atualizar(&mut tx, &ctx, sem_nove.id, edicao).await,
        Err(DbError::TelefoneInvalido(_))
    ));

    // 3. Banco: o CHECK recusa o que escapar do repositório.
    sqlx::query("SAVEPOINT trava")
        .execute(&mut *tx)
        .await
        .unwrap();
    let erro = sqlx::query("INSERT INTO oraculo_contato (tenant_id, telefone) VALUES ($1, $2)")
        .bind(tenant.id)
        .bind("558899212499:66")
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(
        erro.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514"),
        "check_violation"
    );
    sqlx::query("ROLLBACK TO SAVEPOINT trava")
        .execute(&mut *tx)
        .await
        .unwrap();
    let erro = sqlx::query(
        "INSERT INTO whatsapp_whitelist (tenant_id, name, phone_number) VALUES ($1, 'x', $2)",
    )
    .bind(tenant.id)
    // Sufixo de aparelho cabe no VARCHAR(20) da coluna: assim é o CHECK
    // (23514), e não o tamanho (22001), quem recusa.
    .bind("558899212499:66")
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        erro.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514")
    );
    sqlx::query("ROLLBACK TO SAVEPOINT trava")
        .execute(&mut *tx)
        .await
        .unwrap();

    // 4. As funções SQL da limpeza dão a resposta da regra Rust.
    let casos: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        r#"SELECT t, telefone_canonico_legado(t), telefone_chave(telefone_canonico_legado(t))
             FROM UNNEST(ARRAY['558899212422:66', '558899212422', '5588999212422',
                               '558899212422.0:3@s.whatsapp.net', '123456789012345@lid',
                               '120363000000000000@g.us', '', '(88) 9 9921-2422',
                               'Maria']) AS t"#,
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let de = |t: &str| {
        casos
            .iter()
            .find(|(x, _, _)| x == t)
            .map(|(_, c, k)| (c.clone(), k.clone()))
            .unwrap()
    };
    let chave = Some("5588999212422".to_string());
    assert_eq!(
        de("558899212422:66"),
        (Some("558899212422".into()), chave.clone())
    );
    assert_eq!(
        de("558899212422"),
        (Some("558899212422".into()), chave.clone())
    );
    assert_eq!(
        de("5588999212422"),
        (Some("5588999212422".into()), chave.clone())
    );
    assert_eq!(
        de("558899212422.0:3@s.whatsapp.net"),
        (Some("558899212422".into()), chave.clone())
    );
    assert_eq!(de("123456789012345@lid"), (None, None));
    assert_eq!(de("120363000000000000@g.us"), (None, None));
    assert_eq!(de(""), (None, None));
    assert_eq!(
        de("(88) 9 9921-2422"),
        (Some("5588999212422".into()), chave)
    );
    assert_eq!(de("Maria"), (None, None));
    // A chave SQL é a mesma da regra Rust.
    for t in [
        "558899212422",
        "5588999212422",
        "551133334444",
        "14155550123",
    ] {
        let sql: String = sqlx::query_scalar("SELECT telefone_chave($1)")
            .bind(t)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(sql, domain_whatsapp::telefone::chave(t), "{t}");
    }

    tx.rollback().await.unwrap();
}

/// C2 (plano 44) — e-mail e retrato do cartão CNPJ: gravados no create; o
/// update sem retrato não apaga o que estava; o update com retrato troca;
/// a leitura devolve tudo; outro tenant não enxerga (RLS).
#[tokio::test]
async fn test_cliente_grava_email_e_retrato_do_cartao_cnpj() {
    use infrastructure_postgres::clientes::clientes::{self as repo, DadosCliente, RetratoCnpj};

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Cartao CNPJ").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let quando = chrono::DateTime::from_timestamp_millis(1_797_471_000_000).unwrap();
    let retrato = |razao: &str| RetratoCnpj {
        cartao: serde_json::json!({ "razao_social": razao, "situacao_cadastral": "ATIVA" }),
        consultado_em: quando,
        fonte: "BrasilAPI".into(),
    };
    let base = DadosCliente {
        nome_fantasia: "Empresa Cartao".into(),
        tipo: Some("pj".into()),
        cnpj: Some("00000000000191".into()),
        email: Some("contato@empresa.com.br".into()),
        cartao: Some(retrato("EMPRESA SA")),
        ..Default::default()
    };
    let id = repo::criar_cliente(&mut tx, &ctx, &base).await.unwrap();
    let lido = repo::buscar_cliente(&mut tx, &ctx, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lido.email, "contato@empresa.com.br");
    assert_eq!(
        lido.cartao_cnpj.as_ref().unwrap()["razao_social"],
        "EMPRESA SA"
    );
    assert_eq!(lido.cartao_cnpj_em, Some(quando));
    assert_eq!(lido.cartao_cnpj_fonte, "BrasilAPI");

    // Update sem retrato (o app só editou o nome): o retrato fica.
    let sem_retrato = DadosCliente {
        nome_fantasia: "Empresa Cartao Editada".into(),
        cartao: None,
        ..base.clone()
    };
    assert_eq!(
        repo::campos_alterados(&lido, &sem_retrato),
        vec!["nome_fantasia"]
    );
    assert!(repo::atualizar_cliente(&mut tx, &ctx, id, &sem_retrato)
        .await
        .unwrap());
    let lido = repo::buscar_cliente(&mut tx, &ctx, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lido.nome_fantasia, "Empresa Cartao Editada");
    assert_eq!(
        lido.cartao_cnpj.as_ref().unwrap()["razao_social"],
        "EMPRESA SA"
    );

    // Update com retrato novo (o "Buscar" de novo): troca e conta como mudança.
    let com_retrato = DadosCliente {
        cartao: Some(retrato("EMPRESA NOVA SA")),
        ..sem_retrato.clone()
    };
    assert_eq!(
        repo::campos_alterados(&lido, &com_retrato),
        vec!["cartao_cnpj"]
    );
    repo::atualizar_cliente(&mut tx, &ctx, id, &com_retrato)
        .await
        .unwrap();
    let lido = repo::buscar_cliente(&mut tx, &ctx, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        lido.cartao_cnpj.as_ref().unwrap()["razao_social"],
        "EMPRESA NOVA SA"
    );
    // A listagem também traz o e-mail e o retrato.
    let lista = repo::listar_clientes(&mut tx, &ctx, "Cartao", false, 10)
        .await
        .unwrap();
    assert_eq!(lista.len(), 1);
    assert_eq!(lista[0].email, "contato@empresa.com.br");
    assert!(lista[0].cartao_cnpj.is_some());

    // RLS: o tenant B não enxerga o cliente do A.
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant Cartao CNPJ B").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);
    assert!(repo::buscar_cliente(&mut tx, &ctx_b, id)
        .await
        .unwrap()
        .is_none());

    tx.rollback().await.unwrap();
}
