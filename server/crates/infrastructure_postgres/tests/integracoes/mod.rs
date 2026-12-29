use std::sync::Arc;

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::crypto::CipherManager;
use infrastructure_postgres::integracoes::{
    whatsapp::{
        PostgresWhatsappContactRepository, PostgresWhatsappInstanceRepository,
        WhatsappContactRepository, WhatsappInstanceRepository,
    },
    whitelist::{PostgresWhiteListRepository, WhiteListRepository},
};

/// Chave de teste determinística (32 bytes válidos), mesmo padrão de tests/tenants/mod.rs.
fn cipher_teste() -> Arc<CipherManager> {
    let key_str = "MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDE=";
    std::env::set_var("ENCRYPTION_KEY", key_str);
    Arc::new(CipherManager::new_from_env().unwrap())
}

#[tokio::test]
async fn test_evolution_sync_crud() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let cipher = cipher_teste();

    let instance_repo = PostgresWhatsappInstanceRepository;
    let contact_repo = PostgresWhatsappContactRepository;

    // 1. Setup Tenant
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Evolution").await;

    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // 2. Criar EvolutionInstance
    let inst_name = "whatsapp-evolution-1";
    let inst = instance_repo
        .criar(
            &mut tx,
            &ctx,
            &cipher,
            inst_name,
            "api-key-test",
            "evolution",
        )
        .await
        .expect("Falha ao criar instância Whatsapp");
    assert_eq!(inst.name, inst_name);
    assert_eq!(inst.connection_state, "unknown");
    assert_eq!(inst.api_key, "api-key-test", "api_key deve vir decifrada");

    // A coluna crua no banco nunca guarda o plaintext — só {ciphertext,nonce,tag}.
    let raw_api_key: serde_json::Value = sqlx::query_scalar!(
        "SELECT api_key FROM whatsapp_instance WHERE id = $1",
        inst.id
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert!(raw_api_key.get("ciphertext").is_some());
    assert_ne!(
        raw_api_key
            .get("ciphertext")
            .and_then(|v| v.as_str())
            .unwrap_or_default(),
        "api-key-test",
        "api_key nunca deve ficar em texto plano na coluna"
    );

    // Buscar por Name
    let inst_busca = instance_repo
        .buscar_por_name(&mut tx, &ctx, &cipher, inst_name)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inst_busca.id, inst.id);
    assert_eq!(inst_busca.api_key, "api-key-test");

    // 3. Atualizar Estado
    sqlx::query!(
        "UPDATE whatsapp_instance SET instance_id = 'inst-uuid-123' WHERE id = $1",
        inst.id
    )
    .execute(&mut *tx)
    .await
    .unwrap();

    instance_repo
        .atualizar_estado(&mut tx, &ctx, inst.id, "connected")
        .await
        .expect("Falha ao atualizar estado");

    let inst_atualizada = instance_repo
        .buscar_por_name(&mut tx, &ctx, &cipher, inst_name)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inst_atualizada.connection_state, "connected");

    // Listar Ativas
    let lista = instance_repo
        .listar_ativas(&mut tx, &ctx, &cipher)
        .await
        .unwrap();
    assert_eq!(lista.len(), 1);
    assert_eq!(lista[0].id, inst.id);

    // 4. Criar ou Atualizar EvolutionContact
    let jid = "5511999998888@s.whatsapp.net";
    let contact = contact_repo
        .criar_ou_atualizar(&mut tx, &ctx, inst.id, jid, None)
        .await
        .expect("Falha ao criar contato evolution");
    assert_eq!(contact.jid.as_deref(), Some(jid));
    assert!(contact.contact_id.is_none());

    // Buscar por JID
    let contact_busca = contact_repo
        .buscar_por_jid(&mut tx, &ctx, jid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(contact_busca.id, contact.id);

    // Upsert (mesmo JID → mesmo ID)
    let contact_up = contact_repo
        .criar_ou_atualizar(&mut tx, &ctx, inst.id, jid, None)
        .await
        .unwrap();
    assert_eq!(contact_up.id, contact.id);

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn test_whitelist_crud() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let whitelist_repo = PostgresWhiteListRepository;

    // Setup Tenant
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Whitelist").await;

    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // 1. Criar Whitelist
    let phone = "5511912345678";
    let wl = whitelist_repo
        .criar(&mut tx, &ctx, "Cliente Whitelisted", phone, None)
        .await
        .expect("Falha ao criar whitelist");
    assert_eq!(wl.phone_number, phone);
    assert!(wl.active);

    // 2. Verificar se está na lista
    let na_lista = whitelist_repo
        .esta_na_lista(&mut tx, &ctx, phone)
        .await
        .unwrap();
    assert!(na_lista, "Telefone deveria estar na whitelist!");

    let nao_na_lista = whitelist_repo
        .esta_na_lista(&mut tx, &ctx, "5511988887777")
        .await
        .unwrap();
    assert!(!nao_na_lista, "Telefone não deveria estar na whitelist!");

    // 3. Listar ativas
    let lista = whitelist_repo.listar_ativas(&mut tx, &ctx).await.unwrap();
    assert_eq!(lista.len(), 1);
    assert_eq!(lista[0].id, wl.id);

    // F0: o remetente chega pelo JID sem o nono dígito; o número ignorado foi
    // digitado com ele. É o mesmo celular, e tem de ser ignorado.
    whitelist_repo
        .criar(&mut tx, &ctx, "Celular antigo", "5511987654321", None)
        .await
        .expect("Falha ao criar whitelist");
    let pelo_jid = whitelist_repo
        .esta_na_lista(&mut tx, &ctx, "551187654321")
        .await
        .unwrap();
    assert!(pelo_jid, "a forma sem o nono dígito também está na lista");

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn test_integracoes_rls_isolation() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let cipher = cipher_teste();
    let instance_repo = PostgresWhatsappInstanceRepository;
    let whitelist_repo = PostgresWhiteListRepository;

    // Setup Tenant A
    let tenant_a = criar_tenant_para_teste(&mut tx, "Tenant A Integracoes").await;

    configurar_tenant_transacao(&mut tx, tenant_a.id).await;
    let ctx_a = criar_contexto_teste(tenant_a.id);

    let _inst_a = instance_repo
        .criar(
            &mut tx,
            &ctx_a,
            &cipher,
            "instancia-a",
            "key-a",
            "evolution",
        )
        .await
        .unwrap();

    let phone_a = "5511999991111";
    whitelist_repo
        .criar(&mut tx, &ctx_a, "WL A", phone_a, None)
        .await
        .unwrap();

    // Setup Tenant B — tenta acessar registros do Tenant A
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant B Integracoes").await;

    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);

    let busca_inst = instance_repo
        .buscar_por_name(&mut tx, &ctx_b, &cipher, "instancia-a")
        .await
        .unwrap();
    assert!(
        busca_inst.is_none(),
        "Tenant B acessou instância do Tenant A!"
    );

    let esta_na_lista_b = whitelist_repo
        .esta_na_lista(&mut tx, &ctx_b, phone_a)
        .await
        .unwrap();
    assert!(
        !esta_na_lista_b,
        "Tenant B enxergou número da whitelist do Tenant A!"
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn test_whatsapp_repo_extended() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let cipher = cipher_teste();
    let instance_repo = PostgresWhatsappInstanceRepository;

    // Setup Tenant
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Extended").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    // 1. Criar
    let inst = instance_repo
        .criar(
            &mut tx,
            &ctx,
            &cipher,
            "whatsapp-ext",
            "api-key-ext",
            "evolution",
        )
        .await
        .unwrap();

    // 2. Buscar por ID
    let inst_id = instance_repo
        .buscar_por_id(&mut tx, &ctx, &cipher, inst.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inst_id.name, "whatsapp-ext");
    assert_eq!(inst_id.api_key, "api-key-ext");

    // 3. Atualizar Provider ID
    instance_repo
        .atualizar_instancia_provider_id(
            &mut tx,
            &ctx,
            inst.id,
            "prov-id-xyz",
            Some("5511999990000"),
        )
        .await
        .unwrap();

    // 4. Buscar por Instance ID
    let inst_prov = instance_repo
        .buscar_por_instance_id(&mut tx, &ctx, &cipher, "prov-id-xyz")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inst_prov.id, inst.id);
    assert_eq!(inst_prov.phone_number.as_deref(), Some("5511999990000"));

    // 5. Admin Listar Todas Conectadas (precisa de RLS bypass ou escopo admin)
    let err_admin = instance_repo
        .admin_listar_todas_conectadas(&mut tx, &ctx, &cipher)
        .await;
    assert!(
        err_admin.is_err(),
        "Deveria falhar por falta de permissão de admin"
    );

    // Criar ctx de admin
    let mut ctx_admin = ctx.clone();
    ctx_admin.user_scopes.push("operacional:admin".to_string());

    let conectadas = instance_repo
        .admin_listar_todas_conectadas(&mut tx, &ctx_admin, &cipher)
        .await
        .unwrap();
    assert!(!conectadas.is_empty());

    // 6. Admin Deletar Instancia
    instance_repo
        .admin_deletar_instancia(&mut tx, &ctx_admin, inst.id)
        .await
        .unwrap();

    // Verificar que foi deletada
    let inst_del = instance_repo
        .buscar_por_id(&mut tx, &ctx, &cipher, inst.id)
        .await
        .unwrap();
    assert!(inst_del.is_none());

    tx.rollback().await.unwrap();
}

/// O detalhe da conexão roda a consulta de verdade contra o esquema migrado.
///
/// A consulta é `query_as` em texto (sem checagem do `sqlx prepare`), e citava
/// `oraculo_mensagem.data_envio`, coluna que não existe: toda abertura do
/// detalhe falhava com "falha temporária" no painel e no MCP, e nenhum teste
/// executava o SQL.
#[tokio::test]
async fn test_detalhe_da_conexao_executa_no_esquema_real() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let cipher = cipher_teste();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Detalhe Conexao").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let inst = PostgresWhatsappInstanceRepository
        .criar(&mut tx, &ctx, &cipher, "detalhe-1", "k", "evolution")
        .await
        .expect("Falha ao criar instância Whatsapp");

    let detalhe = infrastructure_postgres::integracoes::conexoes::detalhe(&mut tx, &ctx, inst.id)
        .await
        .expect("a consulta do detalhe precisa rodar no esquema migrado")
        .expect("a conexão recém-criada tem detalhe");

    assert_eq!(detalhe.id, inst.id);
    assert_eq!(detalhe.atendimentos_abertos, 0);
    assert_eq!(detalhe.mensagens_24h, 0);

    // Outro id do mesmo tenant: não existe, e isso não é erro.
    let ausente =
        infrastructure_postgres::integracoes::conexoes::detalhe(&mut tx, &ctx, inst.id + 1_000_000)
            .await
            .unwrap();
    assert!(ausente.is_none());

    tx.rollback().await.unwrap();
}

/// Renomear muda só o que a equipe vê: o `name`, endereço no provedor, fica.
#[tokio::test]
async fn renomear_conexao_troca_o_nome_visto_e_preserva_o_do_provedor() {
    use infrastructure_postgres::integracoes::conexoes::{self, Renomeacao};

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let cipher = cipher_teste();
    let repo = PostgresWhatsappInstanceRepository;

    let outro = criar_tenant_para_teste(&mut tx, "Tenant Renomear B").await;
    configurar_tenant_transacao(&mut tx, outro.id).await;
    let ctx_outro = criar_contexto_teste(outro.id);
    let alheia = repo
        .criar(&mut tx, &ctx_outro, &cipher, "renomear-b", "k", "evolution")
        .await
        .unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Renomear A").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);
    let vendas = repo
        .criar(&mut tx, &ctx, &cipher, "renomear-1", "k", "evolution")
        .await
        .unwrap();
    let suporte = repo
        .criar(&mut tx, &ctx, &cipher, "renomear-2", "k", "evolution")
        .await
        .unwrap();

    let r = conexoes::renomear(&mut tx, &ctx, vendas.id, "Vendas")
        .await
        .unwrap();
    assert_eq!(
        r,
        Renomeacao::Feita {
            anterior: "renomear-1".into()
        }
    );
    // Nome já visto em outra conexão, com ou sem maiúsculas.
    for repetido in ["VENDAS", "Vendas"] {
        let r = conexoes::renomear(&mut tx, &ctx, suporte.id, repetido)
            .await
            .unwrap();
        assert_eq!(r, Renomeacao::NomeEmUso);
    }
    // Manter o próprio nome, só mudando a caixa, vale.
    let r = conexoes::renomear(&mut tx, &ctx, vendas.id, "VENDAS")
        .await
        .unwrap();
    assert_eq!(
        r,
        Renomeacao::Feita {
            anterior: "Vendas".into()
        }
    );
    let r = conexoes::renomear(&mut tx, &ctx, alheia.id, "Invadida")
        .await
        .unwrap();
    assert_eq!(r, Renomeacao::NaoEncontrada);

    let detalhe = conexoes::detalhe(&mut tx, &ctx, vendas.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detalhe.name, "VENDAS");
    let lista = conexoes::departamentos_das_conexoes(&mut tx, &ctx)
        .await
        .unwrap();
    let nome_de = |id: i32| {
        lista
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .nome_exibicao
            .clone()
    };
    assert_eq!(nome_de(vendas.id).as_deref(), Some("VENDAS"));
    assert_eq!(nome_de(suporte.id), None);
    let no_provedor = repo
        .buscar_por_id(&mut tx, &ctx, &cipher, vendas.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(no_provedor.name, "renomear-1");

    tx.rollback().await.unwrap();
}
