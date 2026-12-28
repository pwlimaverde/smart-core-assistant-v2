//! Salto de migração (plano 47, F3): a produção está na 0054 e receberá de uma
//! vez tudo o que veio depois. Roda num banco próprio, criado e apagado aqui.

use infrastructure_postgres::connection::MIGRACOES;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::PgPool;
use std::str::FromStr;
use uuid::Uuid;

use crate::common::carregar_env_teste;

/// Contato sintético como a produção antiga o gravaria.
async fn contato(pool: &PgPool, tenant: Uuid, telefone: Option<&str>, dias: i32) -> i32 {
    sqlx::query_scalar(
        "INSERT INTO oraculo_contato (tenant_id, telefone, nome_contato, email, data_cadastro)
         VALUES ($1, $2, 'Pessoa Exemplo', 'geral@exemplo.com', NOW() - make_interval(days => $3))
         RETURNING id",
    )
    .bind(tenant)
    .bind(telefone)
    .bind(dias)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Uma conversa com uma mensagem.
async fn conversa(pool: &PgPool, tenant: Uuid, contato: i32) -> i32 {
    let id: i32 = sqlx::query_scalar(
        "INSERT INTO oraculo_atendimento (tenant_id, contato_id) VALUES ($1, $2) RETURNING id",
    )
    .bind(tenant)
    .bind(contato)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oraculo_mensagem (tenant_id, atendimento_id, conteudo) VALUES ($1, $2, 'oi')",
    )
    .bind(tenant)
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
    id
}

/// Os números vivos do contato: `(telefone, tipo, principal)`.
async fn numeros(pool: &PgPool, contato: i32) -> Vec<(String, String, bool)> {
    sqlx::query_as(
        "SELECT telefone, tipo, principal FROM oraculo_contato_telefone
          WHERE contato_id = $1 AND excluido_em IS NULL ORDER BY id",
    )
    .bind(contato)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn da_conversa(pool: &PgPool, conversa: i32) -> (i32, Option<String>) {
    sqlx::query_as("SELECT contato_id, telefone_conversa FROM oraculo_atendimento WHERE id = $1")
        .bind(conversa)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn roteiro(pool: &PgPool) {
    MIGRACOES.run_to(54, pool).await.expect("até a 0054");

    sqlx::query(
        "INSERT INTO auth_user (id, username, email, is_active, is_staff, is_superuser)
         VALUES (1, 'salto', 'salto@exemplo.com', true, false, false)",
    )
    .execute(pool)
    .await
    .unwrap();
    let tenant = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO tenants_tenant (id, name, slug, api_key, owner_id)
         VALUES ($1, 'Tenant Salto', 'tenant-salto', 'chave-salto', 1)",
    )
    .bind(tenant)
    .execute(pool)
    .await
    .unwrap();

    // O mesmo celular em duas formas: o mais antigo é o principal da união.
    let antigo = contato(pool, tenant, Some("5511987650102"), 30).await;
    let repetido = contato(pool, tenant, Some("551187650102"), 10).await;
    let quinze_digitos = contato(pool, tenant, Some("123456789012345"), 5).await;
    let sem_telefone = contato(pool, tenant, None, 5).await;
    let com_aparelho = contato(pool, tenant, Some("5588999212422:66"), 5).await;
    let texto = contato(pool, tenant, Some("grupo-antigo"), 5).await;
    let excluido = contato(pool, tenant, Some("5511900000009"), 5).await;
    sqlx::query("UPDATE oraculo_contato SET excluido_em = NOW() WHERE id = $1")
        .bind(excluido)
        .execute(pool)
        .await
        .unwrap();

    let mut empresas = Vec::new();
    for nome in ["Empresa Um", "Empresa Dois"] {
        let cliente: i32 = sqlx::query_scalar(
            "INSERT INTO oraculo_cliente (tenant_id, nome_fantasia) VALUES ($1, $2) RETURNING id",
        )
        .bind(tenant)
        .bind(nome)
        .fetch_one(pool)
        .await
        .unwrap();
        empresas.push(cliente);
    }
    // Ligadas na ordem inversa: a principal é a de menor id, como a ficha mostrava.
    for cliente in empresas.iter().rev() {
        sqlx::query(
            "INSERT INTO oraculo_cliente_contatos (tenant_id, cliente_id, contato_id)
             VALUES ($1, $2, $3)",
        )
        .bind(tenant)
        .bind(cliente)
        .bind(com_aparelho)
        .execute(pool)
        .await
        .unwrap();
    }

    let mut conversas = Vec::new();
    for c in [
        antigo,
        repetido,
        quinze_digitos,
        sem_telefone,
        com_aparelho,
        texto,
        excluido,
    ] {
        conversas.push(conversa(pool, tenant, c).await);
    }

    // Uma duplicata que apareça entre a limpeza (0066) e os números (0073) não
    // pode derrubar a migração.
    MIGRACOES.run_to(72, pool).await.expect("até a 0072");
    let dono = contato(pool, tenant, Some("5511987650555"), 20).await;
    let tardio = contato(pool, tenant, Some("551187650555"), 1).await;
    let conversa_do_tardio = conversa(pool, tenant, tardio).await;

    MIGRACOES.run(pool).await.expect("da 0072 à última");
    let pendentes = MIGRACOES
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .count() as i64;
    let aplicadas: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(aplicadas, pendentes);

    // Nenhuma conversa nem mensagem se perdeu.
    let (total, mensagens): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM oraculo_atendimento), (SELECT COUNT(*) FROM oraculo_mensagem)",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!((total, mensagens), (8, 8));

    let telefone = |t: &str| vec![(t.to_string(), "telefone".to_string(), true)];
    // Unidos pela 0066: um número só, no mais antigo, com as duas conversas.
    assert_eq!(numeros(pool, antigo).await, telefone("5511987650102"));
    assert!(numeros(pool, repetido).await.is_empty());
    for c in &conversas[..2] {
        assert_eq!(
            da_conversa(pool, *c).await,
            (antigo, Some("5511987650102".into()))
        );
    }
    // 15 dígitos: continua, marcado como não reconhecido.
    assert_eq!(
        numeros(pool, quinze_digitos).await,
        vec![("123456789012345".into(), "indefinido".into(), true)]
    );
    assert_eq!(
        da_conversa(pool, conversas[2]).await.1.as_deref(),
        Some("123456789012345")
    );
    // Sem telefone e fora do formato: sem número, e a conversa segue lá.
    for (c, i) in [(sem_telefone, 3), (texto, 5)] {
        assert!(numeros(pool, c).await.is_empty());
        assert_eq!(da_conversa(pool, conversas[i]).await, (c, None));
    }
    assert_eq!(numeros(pool, com_aparelho).await, telefone("5588999212422"));
    assert!(numeros(pool, excluido).await.is_empty());

    let principais: Vec<i32> = sqlx::query_scalar(
        "SELECT cliente_id FROM oraculo_cliente_contatos WHERE contato_id = $1 AND principal",
    )
    .bind(com_aparelho)
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(principais, vec![empresas[0]]);
    let email: String = sqlx::query_scalar(
        "SELECT email FROM oraculo_contato_email WHERE contato_id = $1 AND principal",
    )
    .bind(antigo)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(email, "geral@exemplo.com");

    // A duplicata tardia: o número é do mais antigo; o outro fica como estava,
    // sem número próprio, e a conversa dele guarda o telefone.
    assert_eq!(numeros(pool, dono).await, telefone("5511987650555"));
    assert!(numeros(pool, tardio).await.is_empty());
    assert_eq!(
        da_conversa(pool, conversa_do_tardio).await,
        (tardio, Some("551187650555".into()))
    );
}

/// Roda `roteiro` num banco próprio, apagado no fim mesmo se ele falhar.
async fn em_banco_proprio<F>(roteiro: impl FnOnce(PgPool) -> F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    carregar_env_teste();
    let url = std::env::var("DATABASE_ADMIN_URL").expect("DATABASE_ADMIN_URL");
    let opcoes = PgConnectOptions::from_str(&url).unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(opcoes.clone())
        .await
        .unwrap();
    let banco = format!("salto_{}", Uuid::new_v4().simple());
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {banco}")))
        .execute(&admin)
        .await
        .unwrap();

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(opcoes.database(&banco))
        .await
        .unwrap();
    // Em tarefa separada: se uma conferência falhar, o banco sai mesmo assim.
    let resultado = tokio::spawn(roteiro(pool.clone())).await;
    pool.close().await;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE {banco} WITH (FORCE)"
    )))
    .execute(&admin)
    .await
    .unwrap();
    if let Err(erro) = resultado {
        std::panic::resume_unwind(erro.into_panic());
    }
}

#[tokio::test]
async fn test_salto_da_0054_ate_a_ultima() {
    em_banco_proprio(|pool| async move { roteiro(&pool).await }).await;
}

async fn setting(pool: &PgPool, chave: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM settings_manager_coresettings WHERE key = $1")
        .bind(chave)
        .fetch_optional(pool)
        .await
        .unwrap()
}

async fn gravar(pool: &PgPool, chave: &str, valor: &str) {
    sqlx::query(
        "INSERT INTO settings_manager_coresettings (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
    )
    .bind(chave)
    .bind(valor)
    .execute(pool)
    .await
    .unwrap();
}

/// 0078 num banco novo: nenhum padrão aponta para modelo com data de saída.
#[tokio::test]
async fn test_0078_troca_os_modelos_padrao() {
    em_banco_proprio(|pool| async move {
        MIGRACOES.run_to(76, &pool).await.expect("até a 0076");
        assert_eq!(setting(&pool, "MODEL").await.unwrap(), "gpt-4o-mini");
        MIGRACOES.run(&pool).await.expect("até a última");

        for (chave, esperado) in [
            ("LLM_CLASS", "ChatMaritaca"),
            ("MODEL", "S5-br-sp"),
            ("LLM_RESERVA_CLASS", "ChatGoogleGenerativeAI"),
            ("LLM_RESERVA_MODEL", "gemini-3.5-flash-lite"),
            ("VISION_PROVIDER", "google"),
            ("VISION_MODEL", "gemini-3.5-flash-lite"),
            ("TRANSCRIPTION_PROVIDER", "groq"),
            ("TRANSCRIPTION_MODEL", "whisper-large-v3-turbo"),
            ("EMBEDDINGS_MODEL", "text-embedding-3-small"),
            ("AUTH_FALLBACK_ROLE_HABILITADO", "false"),
        ] {
            assert_eq!(setting(&pool, chave).await.as_deref(), Some(esperado));
        }
        let vencidos: i64 = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM feature_flags WHERE key = 'chat_gpt_4o')
                  + (SELECT COUNT(*) FROM settings_manager_coresettings
                      WHERE description LIKE '%cota gratuita%')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(vencidos, 0);
        // O que o login consulta: sem permissão explícita, só leitura.
        assert!(
            !infrastructure_postgres::tenants::tenants::fallback_de_papel_habilitado(&pool)
                .await
                .unwrap()
        );
    })
    .await;
}

/// 0078 sobre valores escolhidos por alguém: nada muda, nem pela metade.
#[tokio::test]
async fn test_0078_preserva_valor_personalizado() {
    let escolhidos = [
        // Só o modelo é próprio; o provedor é o padrão antigo.
        ("LLM_CLASS", "ChatOpenAI"),
        ("MODEL", "gpt-escolhido"),
        // Só o provedor é próprio.
        ("VISION_PROVIDER", "groq"),
        ("VISION_MODEL", "gpt-4o"),
        // Par todo próprio.
        ("TRANSCRIPTION_PROVIDER", "groq"),
        ("TRANSCRIPTION_MODEL", "whisper-large-v3"),
        ("LLM_RESERVA_CLASS", "ChatGroq"),
        ("LLM_RESERVA_MODEL", "modelo-escolhido"),
        ("AUTH_FALLBACK_ROLE_HABILITADO", "true"),
    ];
    em_banco_proprio(move |pool| async move {
        MIGRACOES.run_to(76, &pool).await.expect("até a 0076");
        for (chave, valor) in escolhidos {
            gravar(&pool, chave, valor).await;
        }
        MIGRACOES.run(&pool).await.expect("até a última");
        for (chave, valor) in escolhidos {
            assert_eq!(setting(&pool, chave).await.as_deref(), Some(valor));
        }
    })
    .await;
}
