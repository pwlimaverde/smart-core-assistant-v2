//! Configuração da sugestão de escrita por IA (plano 46): modo, modelo próprio
//! e limites, resolvidos pela cascata empresa > global.
//!
//! O recurso custa dinheiro por pedido, então todo valor torto cai no lado que
//! não gasta: modo desconhecido vira `bloqueada` e número ilegível volta ao
//! padrão de fábrica.

use std::collections::HashMap;

/// O que a empresa permite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModoSugestao {
    /// Ninguém usa e o controle nem aparece no chat.
    #[default]
    Bloqueada,
    /// Disponível, mas cada atendente precisa ligar para si.
    Desligada,
    /// Vale para todos, e cada atendente pode desligar para si.
    Ligada,
}

impl ModoSugestao {
    /// `None` para qualquer coisa fora dos três valores aceitos.
    pub fn de(valor: &str) -> Option<Self> {
        match valor.trim().to_lowercase().as_str() {
            "bloqueada" => Some(Self::Bloqueada),
            "desligada" => Some(Self::Desligada),
            "ligada" => Some(Self::Ligada),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bloqueada => "bloqueada",
            Self::Desligada => "desligada",
            Self::Ligada => "ligada",
        }
    }

    /// Empresa > global > `bloqueada`.
    pub fn resolver(do_tenant: Option<&str>, core: &HashMap<String, String>) -> Self {
        if let Some(modo) = do_tenant.and_then(Self::de) {
            return modo;
        }
        core.get("SUGESTAO_ESCRITA_MODO")
            .and_then(|v| Self::de(v))
            .unwrap_or_default()
    }
}

/// A configuração efetiva de uma empresa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigSugestaoEscrita {
    pub modo: ModoSugestao,
    /// Provedor e modelo que vão responder, já com a troca só desta função
    /// aplicada (ou os da empresa, sem ela).
    pub llm_class: String,
    pub model: String,
    pub pausa_ms: i32,
    pub min_caracteres: i32,
    pub max_caracteres: i32,
    pub teto_usuario_minuto: u64,
    pub teto_tenant_hora: u64,
    pub teto_tenant_dia: u64,
}

impl Default for ConfigSugestaoEscrita {
    fn default() -> Self {
        Self::resolver(None, "", "", &HashMap::new())
    }
}

impl ConfigSugestaoEscrita {
    /// `llm_class` e `model` são os da empresa, já resolvidos.
    pub fn resolver(
        modo_do_tenant: Option<&str>,
        llm_class: &str,
        model: &str,
        core: &HashMap<String, String>,
    ) -> Self {
        let texto = |chave: &str| core.get(chave).map(|v| v.trim()).unwrap_or_default();
        let inteiro = |chave: &str, padrao: i32, min: i32, max: i32| {
            texto(chave)
                .parse::<i32>()
                .unwrap_or(padrao)
                .clamp(min, max)
        };
        let teto = |chave: &str, padrao: u64| texto(chave).parse::<u64>().unwrap_or(padrao);

        let modelo_proprio = texto("SUGESTAO_ESCRITA_MODEL");
        let classe_propria = texto("SUGESTAO_ESCRITA_LLM_CLASS");
        // Provedor sem modelo é ignorado: mandaria o modelo da empresa para um
        // provedor que não o conhece, e toda sugestão falharia.
        let (llm_class, model) = match (classe_propria, modelo_proprio) {
            (_, "") => (llm_class, model),
            ("", proprio) => (llm_class, proprio),
            (classe, proprio) => (classe, proprio),
        };

        Self {
            modo: ModoSugestao::resolver(modo_do_tenant, core),
            llm_class: llm_class.to_string(),
            model: model.to_string(),
            pausa_ms: inteiro("SUGESTAO_ESCRITA_PAUSA_MS", 1_000, 500, 5_000),
            min_caracteres: inteiro("SUGESTAO_ESCRITA_MIN_CARACTERES", 15, 1, 500),
            // 2.000: acima disso a resposta não cabe no teto de tokens do
            // `ia_engine` e toda sugestão seria descartada.
            max_caracteres: inteiro("SUGESTAO_ESCRITA_MAX_CARACTERES", 1_000, 50, 2_000),
            teto_usuario_minuto: teto("SUGESTAO_ESCRITA_TETO_USUARIO_MINUTO", 12),
            teto_tenant_hora: teto("SUGESTAO_ESCRITA_TETO_TENANT_HORA", 300),
            teto_tenant_dia: teto("SUGESTAO_ESCRITA_TETO_TENANT_DIA", 1_000),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn core(pares: &[(&str, &str)]) -> HashMap<String, String> {
        pares
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn sem_nada_configurado_o_modo_e_bloqueada() {
        let c = ConfigSugestaoEscrita::default();
        assert_eq!(c.modo, ModoSugestao::Bloqueada);
        assert_eq!(c.pausa_ms, 1_000);
        assert_eq!((c.min_caracteres, c.max_caracteres), (15, 1_000));
        assert_eq!(
            (c.teto_usuario_minuto, c.teto_tenant_hora, c.teto_tenant_dia),
            (12, 300, 1_000)
        );
    }

    #[test]
    fn a_empresa_vence_o_global_e_valor_torto_nao_liga() {
        let global = core(&[("SUGESTAO_ESCRITA_MODO", "ligada")]);
        assert_eq!(ModoSugestao::resolver(None, &global), ModoSugestao::Ligada);
        assert_eq!(
            ModoSugestao::resolver(Some("bloqueada"), &global),
            ModoSugestao::Bloqueada
        );
        let torto = core(&[("SUGESTAO_ESCRITA_MODO", "true")]);
        assert_eq!(
            ModoSugestao::resolver(None, &torto),
            ModoSugestao::Bloqueada
        );
        for modo in ["bloqueada", "desligada", "ligada"] {
            assert_eq!(ModoSugestao::de(modo).unwrap().as_str(), modo);
        }
        assert_eq!(ModoSugestao::de("sim"), None);
    }

    #[test]
    fn modelo_proprio_so_troca_o_provedor_quando_ha_modelo() {
        let resolver = |pares: &[(&str, &str)]| {
            let c = ConfigSugestaoEscrita::resolver(
                None,
                "ChatGoogleGenerativeAI",
                "gemini-da-empresa",
                &core(pares),
            );
            (c.llm_class, c.model)
        };
        let da_empresa = (
            "ChatGoogleGenerativeAI".to_string(),
            "gemini-da-empresa".to_string(),
        );
        assert_eq!(resolver(&[]), da_empresa);
        assert_eq!(
            resolver(&[("SUGESTAO_ESCRITA_LLM_CLASS", "ChatGroq")]),
            da_empresa
        );
        assert_eq!(
            resolver(&[("SUGESTAO_ESCRITA_MODEL", "outro")]),
            ("ChatGoogleGenerativeAI".into(), "outro".into())
        );
        assert_eq!(
            resolver(&[
                ("SUGESTAO_ESCRITA_LLM_CLASS", "ChatGroq"),
                ("SUGESTAO_ESCRITA_MODEL", "outro"),
            ]),
            ("ChatGroq".into(), "outro".into())
        );
    }

    #[test]
    fn numeros_ficam_na_faixa_e_ilegivel_volta_ao_padrao() {
        let c = ConfigSugestaoEscrita::resolver(
            None,
            "",
            "",
            &core(&[
                ("SUGESTAO_ESCRITA_PAUSA_MS", "10"),
                ("SUGESTAO_ESCRITA_MAX_CARACTERES", "999999"),
                ("SUGESTAO_ESCRITA_MIN_CARACTERES", "abc"),
                ("SUGESTAO_ESCRITA_TETO_USUARIO_MINUTO", "-1"),
                ("SUGESTAO_ESCRITA_TETO_TENANT_DIA", "0"),
            ]),
        );
        assert_eq!(c.pausa_ms, 500);
        assert_eq!(c.max_caracteres, 2_000);
        assert_eq!(c.min_caracteres, 15);
        assert_eq!(c.teto_usuario_minuto, 12);
        assert_eq!(c.teto_tenant_dia, 0, "zero impede todos os pedidos");
    }
}
