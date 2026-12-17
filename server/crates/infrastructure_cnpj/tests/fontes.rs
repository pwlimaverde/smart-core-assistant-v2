//! As fontes contra um servidor HTTP local (wiremock): nenhuma chamada real à
//! internet no CI.

use application::consulta_cnpj::{ErroFonte, FonteCnpj};
use infrastructure_cnpj::{BrasilApi, CnpjaPublica, MinhaReceita, USER_AGENT};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CNPJ: &str = "00000000000191";

fn base(servidor: &MockServer) -> String {
    format!("{}/cnpj/", servidor.uri())
}

#[tokio::test]
async fn resposta_200_vira_cartao_e_manda_o_user_agent_do_produto() {
    let servidor = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/cnpj/{CNPJ}")))
        .and(header("user-agent", USER_AGENT))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(include_str!("fixtures/brasilapi_00000000000191.json")),
        )
        .expect(1)
        .mount(&servidor)
        .await;

    let cartao = BrasilApi::com_base(&base(&servidor))
        .consultar(CNPJ)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cartao.razao_social, "BANCO DO BRASIL SA");
}

#[tokio::test]
async fn cnpja_200_vira_cartao() {
    let servidor = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/cnpj/{CNPJ}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(include_str!("fixtures/cnpja_00000000000191.json")),
        )
        .mount(&servidor)
        .await;

    let fonte = CnpjaPublica::com_base(&base(&servidor));
    assert_eq!(fonte.nome(), "cnpja");
    let cartao = fonte.consultar(CNPJ).await.unwrap().unwrap();
    assert_eq!(cartao.email, "secex@bb.com.br");
}

#[tokio::test]
async fn resposta_404_e_nao_encontrado() {
    let servidor = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&servidor)
        .await;

    let r = MinhaReceita::com_base(&base(&servidor))
        .consultar(CNPJ)
        .await
        .unwrap();
    assert_eq!(r, None);
}

#[tokio::test]
async fn resposta_429_e_5xx_sao_indisponiveis() {
    for status in [429u16, 500, 503] {
        let servidor = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&servidor)
            .await;

        let r = BrasilApi::com_base(&base(&servidor)).consultar(CNPJ).await;
        assert_eq!(
            r,
            Err(ErroFonte::Indisponivel(format!("http {status}"))),
            "status {status}"
        );
    }
}

#[tokio::test]
async fn corpo_que_nao_e_json_ou_nao_e_cnpj_e_resposta_invalida() {
    let servidor = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/cnpj/11111111111111"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&servidor)
        .await;
    Mock::given(method("GET"))
        .and(path("/cnpj/22222222222222"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"message":"x"}"#))
        .mount(&servidor)
        .await;

    let fonte = BrasilApi::com_base(&base(&servidor));
    assert!(matches!(
        fonte.consultar("11111111111111").await,
        Err(ErroFonte::RespostaInvalida(_))
    ));
    assert!(matches!(
        fonte.consultar("22222222222222").await,
        Err(ErroFonte::RespostaInvalida(_))
    ));
}

#[tokio::test]
async fn servidor_fora_do_ar_e_indisponivel_sem_vazar_o_cnpj() {
    // Porta sem ninguém escutando: falha de conexão.
    let fonte = BrasilApi::com_base("http://127.0.0.1:9/cnpj/");
    match fonte.consultar(CNPJ).await {
        Err(ErroFonte::Indisponivel(motivo)) => assert!(!motivo.contains(CNPJ)),
        outro => panic!("esperava indisponível, veio {outro:?}"),
    }
}
