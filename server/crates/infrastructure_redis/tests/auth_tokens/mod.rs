use infrastructure_redis::{RedisError, RefreshTokenStore, TokenBlocklist};
use uuid::Uuid;

use crate::common::conexao_limpa;

/// N4.4 — teste de rajada do rate limiter genérico: simula N tentativas rápidas
/// (mesma janela) do mesmo recurso/id e valida que o contador cresce
/// monotonicamente e sem perda (INCR é atômico no Redis — não deve haver
/// condição de corrida mesmo disparando concorrentemente).
#[tokio::test]
async fn test_registrar_tentativa_recurso_rajada_conta_sem_perda() {
    let con = conexao_limpa().await;
    let rajada = 50u64;

    let mut handles = Vec::with_capacity(rajada as usize);
    for _ in 0..rajada {
        let mut con = con.clone();
        handles.push(tokio::spawn(async move {
            infrastructure_redis::registrar_tentativa_recurso(&mut con, "webhook", "tenant-x:1", 60)
                .await
        }));
    }

    let mut totais = Vec::with_capacity(rajada as usize);
    for h in handles {
        totais.push(
            h.await
                .unwrap()
                .expect("registrar_tentativa_recurso falhou na rajada"),
        );
    }

    // Todas as RAJADA chamadas concorrentes devem ter incrementado o MESMO
    // contador (INCR atômico) — o maior total observado deve ser exatamente RAJADA.
    assert_eq!(
        *totais.iter().max().unwrap(),
        rajada,
        "contador final deve refletir todas as tentativas da rajada, sem perda"
    );
    // Nenhum total pode exceder a rajada (não pode haver dupla-contagem).
    assert!(totais.iter().all(|&t| t <= rajada));
}

#[tokio::test]
async fn test_should_rotacionar_refresh_quando_token_valido() {
    let mut store = RefreshTokenStore::new(conexao_limpa().await);
    let tenant = Some(Uuid::new_v4());

    store
        .armazenar("hash-a", 1, tenant, "fam-1", 3600)
        .await
        .unwrap();

    let registro = store.validar_e_rotacionar("hash-a").await.unwrap();
    assert_eq!(registro.user_id, 1);
    assert_eq!(registro.tenant_id, tenant);
    assert!(!registro.rotacionado);

    // Novo token na mesma família continua válido.
    store
        .armazenar("hash-b", 1, tenant, "fam-1", 3600)
        .await
        .unwrap();
    let registro2 = store.validar_e_rotacionar("hash-b").await.unwrap();
    assert_eq!(registro2.family_id, "fam-1");
}

#[tokio::test]
async fn test_should_revogar_familia_quando_reuso_detectado() {
    let mut store = RefreshTokenStore::new(conexao_limpa().await);

    store
        .armazenar("hash-x", 7, None, "fam-2", 3600)
        .await
        .unwrap();
    store
        .armazenar("hash-y", 7, None, "fam-2", 3600)
        .await
        .unwrap();

    // Primeiro uso de hash-x: rotaciona normalmente.
    store.validar_e_rotacionar("hash-x").await.unwrap();

    // Reuso de hash-x: detecta e revoga a família inteira.
    let err = store.validar_e_rotacionar("hash-x").await.unwrap_err();
    assert!(matches!(err, RedisError::TokenReuse));

    // hash-y, da mesma família, também foi revogado.
    let err2 = store.validar_e_rotacionar("hash-y").await.unwrap_err();
    assert!(matches!(err2, RedisError::NotFound));
}

/// Inspecionar não gasta o token: ele segue válido para a rotação, quantas vezes
/// for lido. É o que permite repetir a renovação depois de uma falha passageira.
#[tokio::test]
async fn test_inspecionar_nao_gasta_o_token() {
    let mut store = RefreshTokenStore::new(conexao_limpa().await);
    let tenant = Some(Uuid::new_v4());
    store
        .armazenar("hash-i", 3, tenant, "fam-i", 3600)
        .await
        .unwrap();

    for _ in 0..3 {
        let registro = store.inspecionar("hash-i").await.unwrap();
        assert_eq!(registro.user_id, 3);
        assert_eq!(registro.tenant_id, tenant);
        assert!(!registro.rotacionado);
    }

    store.validar_e_rotacionar("hash-i").await.unwrap();
}

/// Duas renovações simultâneas do mesmo token: no máximo uma passa.
#[tokio::test]
async fn test_rotacao_simultanea_gasta_o_token_uma_vez_so() {
    let con = conexao_limpa().await;
    let mut store = RefreshTokenStore::new(con.clone());
    store
        .armazenar("hash-s", 3, None, "fam-s", 3600)
        .await
        .unwrap();

    let tarefas: Vec<_> = (0..8)
        .map(|_| {
            let mut store = RefreshTokenStore::new(con.clone());
            tokio::spawn(async move { store.validar_e_rotacionar("hash-s").await.is_ok() })
        })
        .collect();
    let mut aceitas = 0;
    for tarefa in tarefas {
        aceitas += usize::from(tarefa.await.unwrap());
    }

    assert_eq!(aceitas, 1);
    // As demais foram reuso: a família caiu e o token não voltou sem TTL.
    let err = store.inspecionar("hash-s").await.unwrap_err();
    assert!(matches!(err, RedisError::NotFound), "{err:?}");
}

/// A leitura também detecta reuso: um token gastado derruba a família na hora.
#[tokio::test]
async fn test_inspecionar_token_gastado_revoga_a_familia() {
    let mut store = RefreshTokenStore::new(conexao_limpa().await);
    store
        .armazenar("hash-g", 3, None, "fam-g", 3600)
        .await
        .unwrap();
    store
        .armazenar("hash-h", 3, None, "fam-g", 3600)
        .await
        .unwrap();
    store.validar_e_rotacionar("hash-g").await.unwrap();

    let err = store.inspecionar("hash-g").await.unwrap_err();
    assert!(matches!(err, RedisError::TokenReuse));
    let err2 = store.inspecionar("hash-h").await.unwrap_err();
    assert!(matches!(err2, RedisError::NotFound));
}

#[tokio::test]
async fn test_should_retornar_not_found_quando_token_inexistente() {
    let mut store = RefreshTokenStore::new(conexao_limpa().await);
    let err = store.validar_e_rotacionar("inexistente").await.unwrap_err();
    assert!(matches!(err, RedisError::NotFound));
}

#[tokio::test]
async fn test_should_bloquear_jti_na_blocklist() {
    let mut blocklist = TokenBlocklist::new(conexao_limpa().await);

    assert!(!blocklist.esta_bloqueado("jti-1").await.unwrap());
    blocklist.bloquear("jti-1", 60).await.unwrap();
    assert!(blocklist.esta_bloqueado("jti-1").await.unwrap());
}
