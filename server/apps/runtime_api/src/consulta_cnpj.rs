//! C1 (plano 44) — as portas da consulta de CNPJ ligadas ao `data_redis` e a
//! conversão do resultado para o contrato.
//!
//! A regra (cache, limite, cascata, semáforo) mora em
//! `application::consulta_cnpj`; aqui ficam só o transporte (RPC ao
//! `data_redis`) e a tradução para o `ConsultarCnpjResponse`. Nada aqui loga o
//! CNPJ: o de MEI identifica a pessoa.

use std::time::Duration;

use application::auth::login::{montar_envelope_request, AuthDeps};
use application::consulta_cnpj::{CacheCnpj, LimiteCnpj, ResultadoConsulta};
use async_trait::async_trait;
use contracts::grpc::queries as q;
use contracts::MessageKind;
use uuid::Uuid;

/// Prazo das chamadas ao `data_redis` (cache e limite): curto, porque o
/// caminho alternativo (ir à fonte, ou seguir sem o limite) existe.
const PRAZO_REDIS: Duration = Duration::from_secs(3);

/// Fuso do Brasil (Brasília, sem horário de verão desde 2019) para a data que
/// aparece nas observações: a consulta das 22 h não pode sair com o dia
/// seguinte.
const FUSO_BRASILIA_S: i32 = -3 * 3600;

/// Cache do cartão no `data_redis` (`ObterCartaoCnpj`/`GravarCartaoCnpj`).
pub(crate) struct CacheCnpjRpc<'a> {
    pub deps: &'a AuthDeps,
    pub traceparent: &'a str,
}

#[async_trait]
impl CacheCnpj for CacheCnpjRpc<'_> {
    async fn obter(&self, cnpj: &str) -> Option<ResultadoConsulta> {
        let req = montar_envelope_request(
            Uuid::nil(),
            self.traceparent,
            "ObterCartaoCnpj",
            &serde_json::json!({ "cnpj": cnpj }),
        );
        let resp = self.deps.redis.call(req, PRAZO_REDIS).await.ok()?;
        if resp.kind == MessageKind::Error as i32 {
            return None;
        }
        let corpo: serde_json::Value = serde_json::from_slice(&resp.payload).ok()?;
        let texto = corpo.get("valor")?.as_str()?;
        // Valor ilegível (formato antigo, lixo) = cache miss: a fonte é
        // consultada e o valor bom sobrescreve.
        serde_json::from_str(texto).ok()
    }

    async fn gravar(&self, cnpj: &str, resultado: &ResultadoConsulta, ttl_s: u64) {
        let Ok(valor) = serde_json::to_string(resultado) else {
            return;
        };
        let req = montar_envelope_request(
            Uuid::nil(),
            self.traceparent,
            "GravarCartaoCnpj",
            &serde_json::json!({ "cnpj": cnpj, "valor": valor, "ttl_s": ttl_s }),
        );
        // Best-effort: falhar aqui só custa uma consulta a mais depois.
        if self.deps.redis.call(req, PRAZO_REDIS).await.is_err() {
            tracing::warn!("falha ao gravar o cartão CNPJ no cache");
        }
    }
}

/// Contador por janela no `data_redis` (`RegisterRateLimitAttempt`).
pub(crate) struct LimiteCnpjRpc<'a> {
    pub deps: &'a AuthDeps,
    pub traceparent: &'a str,
}

#[async_trait]
impl LimiteCnpj for LimiteCnpjRpc<'_> {
    async fn tentativa(&self, recurso: &str, id: &str, janela_s: u64) -> Option<u64> {
        let req = montar_envelope_request(
            Uuid::nil(),
            self.traceparent,
            "RegisterRateLimitAttempt",
            &serde_json::json!({ "recurso": recurso, "id": id, "window_s": janela_s }),
        );
        let resp = self.deps.redis.call(req, PRAZO_REDIS).await.ok()?;
        if resp.kind == MessageKind::Error as i32 {
            return None;
        }
        serde_json::from_slice::<serde_json::Value>(&resp.payload)
            .ok()?
            .get("attempts")?
            .as_u64()
    }
}

/// O cartão do domínio no tipo do contrato.
pub(crate) fn cartao_para_proto(c: &application::consulta_cnpj::CartaoCnpj) -> q::CartaoCnpj {
    q::CartaoCnpj {
        razao_social: c.razao_social.clone(),
        nome_fantasia: c.nome_fantasia.clone(),
        situacao_cadastral: c.situacao_cadastral.clone(),
        data_situacao: c.data_situacao.clone(),
        cnae_principal: c.cnae_principal.clone(),
        cnae_principal_descricao: c.cnae_principal_descricao.clone(),
        cnaes_secundarios: c.cnaes_secundarios.clone(),
        porte: c.porte.clone(),
        natureza_juridica: c.natureza_juridica.clone(),
        data_abertura: c.data_abertura.clone(),
        capital_social: c.capital_social.clone(),
        cep: c.cep.clone(),
        logradouro: c.logradouro.clone(),
        numero: c.numero.clone(),
        complemento: c.complemento.clone(),
        bairro: c.bairro.clone(),
        cidade: c.cidade.clone(),
        uf: c.uf.clone(),
        telefone: c.telefone.clone(),
        email: c.email.clone(),
    }
}

/// O resultado (da fonte ou do cache) na resposta da RPC: cartão, observações
/// sugeridas com a fonte e a data da consulta original, aviso de situação e
/// ramo sugerido.
pub(crate) fn resposta_do_resultado(
    resultado: &ResultadoConsulta,
    do_cache: bool,
) -> q::ConsultarCnpjResponse {
    let mut resposta = q::ConsultarCnpjResponse {
        encontrado: resultado.encontrado,
        fonte: resultado.fonte_rotulo.clone(),
        consultado_em: resultado.consultado_em,
        do_cache,
        ..Default::default()
    };
    if let (true, Some(cartao)) = (resultado.encontrado, resultado.cartao.as_ref()) {
        let dia = dia_em_brasilia(resultado.consultado_em);
        resposta.observacoes_sugeridas =
            domain_clientes::observacoes::compor_observacoes(cartao, &resultado.fonte_rotulo, dia);
        resposta.aviso = domain_clientes::cartao::aviso_de_situacao(cartao).unwrap_or_default();
        resposta.ramo_sugerido = cartao.ramo();
        resposta.cartao = Some(cartao_para_proto(cartao));
    }
    resposta
}

/// O dia (em Brasília) de um instante em milissegundos.
fn dia_em_brasilia(ms: i64) -> chrono::NaiveDate {
    let instante = chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default();
    match chrono::FixedOffset::east_opt(FUSO_BRASILIA_S) {
        Some(fuso) => instante.with_timezone(&fuso).date_naive(),
        None => instante.date_naive(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use application::consulta_cnpj::CartaoCnpj;

    fn resultado(encontrado: bool, situacao: &str) -> ResultadoConsulta {
        ResultadoConsulta {
            encontrado,
            cartao: encontrado.then(|| CartaoCnpj {
                razao_social: "BANCO DO BRASIL SA".into(),
                situacao_cadastral: situacao.into(),
                cnae_principal: "6422100".into(),
                cnae_principal_descricao: "Bancos múltiplos, com carteira comercial".into(),
                ..Default::default()
            }),
            fonte: "brasilapi".into(),
            fonte_rotulo: "BrasilAPI".into(),
            // 17/12/2026 01:30 UTC = 16/12/2026 22:30 em Brasília.
            consultado_em: 1_797_471_000_000,
        }
    }

    #[test]
    fn resposta_traz_cartao_observacoes_ramo_e_fonte() {
        let r = resposta_do_resultado(&resultado(true, "ATIVA"), true);
        assert!(r.encontrado);
        assert!(r.do_cache);
        assert_eq!(r.fonte, "BrasilAPI");
        assert_eq!(r.consultado_em, 1_797_471_000_000);
        assert_eq!(r.cartao.unwrap().razao_social, "BANCO DO BRASIL SA");
        assert_eq!(
            r.ramo_sugerido,
            "6422-1/00 — Bancos múltiplos, com carteira comercial"
        );
        assert!(r.observacoes_sugeridas.contains("via BrasilAPI"));
        assert!(r.aviso.is_empty());
    }

    #[test]
    fn data_das_observacoes_e_a_de_brasilia() {
        let r = resposta_do_resultado(&resultado(true, "ATIVA"), false);
        assert!(
            r.observacoes_sugeridas
                .contains("consultados em 16/12/2026"),
            "{}",
            r.observacoes_sugeridas
        );
    }

    #[test]
    fn situacao_baixada_gera_aviso() {
        let r = resposta_do_resultado(&resultado(true, "BAIXADA"), false);
        assert!(r.aviso.contains("BAIXADA"));
        assert!(r.encontrado, "aviso não bloqueia");
    }

    #[test]
    fn nao_encontrado_vem_sem_cartao_nem_observacoes() {
        let r = resposta_do_resultado(&resultado(false, ""), false);
        assert!(!r.encontrado);
        assert!(r.cartao.is_none());
        assert!(r.observacoes_sugeridas.is_empty());
        assert_eq!(r.fonte, "BrasilAPI");
    }
}
