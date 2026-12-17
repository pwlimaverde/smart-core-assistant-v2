use infrastructure_redis::{CachePermissoes, TTL_FLOW_PERMISSIONS_SEGUNDOS};
use uuid::Uuid;

use crate::common::conexao_limpa;

#[tokio::test]
async fn test_should_gravar_e_ler_flow_permissions() {
    let mut cache = CachePermissoes::new(conexao_limpa().await);
    let tenant = Uuid::new_v4();

    // Cache miss inicial.
    assert!(cache
        .obter_flow_permissions(tenant, 1)
        .await
        .unwrap()
        .is_none());

    cache
        .definir_flow_permissions(tenant, 1, &[1, 2, 3], TTL_FLOW_PERMISSIONS_SEGUNDOS)
        .await
        .unwrap();

    assert_eq!(
        cache.obter_flow_permissions(tenant, 1).await.unwrap(),
        Some(vec![1, 2, 3])
    );
}

#[tokio::test]
async fn test_should_invalidar_flow_permissions() {
    let mut cache = CachePermissoes::new(conexao_limpa().await);
    let tenant = Uuid::new_v4();

    cache
        .definir_flow_permissions(tenant, 9, &[5], 60)
        .await
        .unwrap();
    cache.invalidar(tenant, 9).await.unwrap();

    assert!(cache
        .obter_flow_permissions(tenant, 9)
        .await
        .unwrap()
        .is_none());
}

/// C1 (plano 44) — o cartão CNPJ fica no Redis com o TTL pedido e na chave
/// `cnpj:v1:<cnpj>`, sem tenant (dado público compartilhado).
#[tokio::test]
async fn test_should_gravar_e_ler_cartao_cnpj_com_ttl() {
    use infrastructure_redis::{chave_cartao_cnpj, CacheCartaoCnpj};
    use redis::AsyncCommands;

    let mut con = conexao_limpa().await;
    let mut cache = CacheCartaoCnpj::new(con.clone());
    // CNPJ fictício, com letra, para não colidir com outro teste.
    let cnpj = "00000000E08G12";

    assert!(cache.obter(cnpj).await.unwrap().is_none());
    cache
        .gravar(cnpj, r#"{"encontrado":true}"#, 120)
        .await
        .unwrap();
    assert_eq!(
        cache.obter(cnpj).await.unwrap().as_deref(),
        Some(r#"{"encontrado":true}"#)
    );
    let ttl: i64 = con.ttl(chave_cartao_cnpj(cnpj)).await.unwrap();
    assert!(ttl > 0 && ttl <= 120, "ttl {ttl}");
    let _: i64 = con.del(chave_cartao_cnpj(cnpj)).await.unwrap();
}
