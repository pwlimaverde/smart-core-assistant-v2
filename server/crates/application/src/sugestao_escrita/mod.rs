//! Sugestão de escrita por IA enquanto o atendente digita (plano 46).
//!
//! O app espera a pausa e pede; aqui o pedido é conferido de novo, porque o app
//! pode ser antigo ou alterado. A ordem protege o custo:
//!
//! 1. modo da empresa e preferência do atendente ([`Preparo`]);
//! 2. tamanho do texto;
//! 3. **cache em memória** de 10 minutos, com pedidos iguais simultâneos
//!    virando um só. Não vai ao Redis: o texto do atendente ficaria gravado;
//! 4. **vaga** entre as chamadas simultâneas, para não disputar o `ia_engine`
//!    com o robô;
//! 5. **limites** por atendente e por empresa, contando só o que vai à IA. Sem
//!    resposta do contador, não sugere: o limite protege dinheiro e a função é
//!    opcional;
//! 6. a IA, uma tentativa só.
//!
//! LGPD: o texto digitado e a sugestão nunca vão a log, trace, auditoria, banco
//! ou Redis. A chave do cache é um SHA-256.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use observability::usage_metrics::registrar_sugestao_teto_proximo;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use uuid::Uuid;

/// Texto mais curto que isto não tem frase para melhorar ("ok, obrigado").
pub const MINIMO_DE_PALAVRAS: usize = 3;

const VALIDADE_DO_CACHE: Duration = Duration::from_secs(10 * 60);
const CAPACIDADE_DO_CACHE: u64 = 2_000;
const CHAMADAS_SIMULTANEAS: usize = 8;
/// Prazo de tudo depois do preparo. Um pouco acima do prazo da IA (4 s) e
/// abaixo do prazo do app (5 s).
const PRAZO_TOTAL: Duration = Duration::from_millis(4_500);

const JANELA_MINUTO_S: u64 = 60;
const JANELA_HORA_S: u64 = 3_600;
const JANELA_DIA_S: u64 = 24 * 3_600;

/// O que vale para este atendente nesta conversa, resolvido pelo
/// `data_postgres` depois de conferir o acesso ao fluxo.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Preparo {
    /// `false` = bloqueada pela empresa.
    pub disponivel: bool,
    /// Resultado da cascata conversa > atendente > empresa.
    pub ligada: bool,
    pub llm_class: String,
    pub modelo: String,
    /// Instrução de sistema trocada na configuração; vazia = a do `ia_engine`.
    pub instrucao: String,
    pub min_caracteres: usize,
    pub max_caracteres: usize,
    pub teto_usuario_minuto: u64,
    pub teto_tenant_hora: u64,
    pub teto_tenant_dia: u64,
}

/// O que a IA respondeu, já conferido pelo `ia_engine`.
#[derive(Clone, PartialEq, Eq)]
pub enum RespostaDaIa {
    Sugerida(Arc<str>),
    /// O texto já estava bom.
    SemMudanca,
    /// A conferência reprovou a resposta (número, link ou tamanho).
    Descartada,
}

/// `Debug` manual: a sugestão é texto do atendente e não pode ir a log.
impl std::fmt::Debug for RespostaDaIa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Sugerida(_) => "Sugerida",
            Self::SemMudanca => "SemMudanca",
            Self::Descartada => "Descartada",
        })
    }
}

/// A IA não respondeu. O motivo fica no log de quem a chamou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IaIndisponivel;

/// Quem redige a sugestão (o `ia_engine`).
#[async_trait]
pub trait Redator: Send + Sync {
    async fn sugerir(&self, tenant_id: Uuid, texto: &str) -> Result<RespostaDaIa, IaIndisponivel>;
}

/// Contador de tentativas por janela (`RegisterRateLimitAttempt`).
#[async_trait]
pub trait LimiteDeSugestao: Send + Sync {
    /// Quantas vezes `recurso`/`id` foi usado na janela, contando esta.
    /// `None` quando o Redis não respondeu.
    async fn tentativa(&self, recurso: &str, id: &str, janela_s: u64) -> Option<u64>;
}

/// O desfecho de um pedido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desfecho {
    Respondida {
        resposta: RespostaDaIa,
        do_cache: bool,
    },
    /// Bloqueada pela empresa ou desligada pelo atendente.
    Desligada,
    Limite,
    Indisponivel,
    /// Texto fora do tamanho aceito: o app não deveria ter pedido.
    TamanhoInvalido,
}

impl Desfecho {
    /// O valor de `situacao` no contrato, também rótulo da métrica.
    pub fn situacao(&self) -> &'static str {
        match self {
            Self::Respondida { resposta, .. } => match resposta {
                RespostaDaIa::Sugerida(_) => "sugerida",
                RespostaDaIa::SemMudanca => "sem_mudanca",
                RespostaDaIa::Descartada => "descartada",
            },
            Self::Desligada => "desligada",
            Self::Limite => "limite",
            Self::Indisponivel => "indisponivel",
            Self::TamanhoInvalido => "tamanho_invalido",
        }
    }

    pub fn do_cache(&self) -> bool {
        matches!(self, Self::Respondida { do_cache: true, .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Falha {
    Limite,
    Indisponivel,
}

/// A sugestão: cache, vaga, limites e IA.
pub struct SugestaoDeEscrita {
    cache: moka::future::Cache<[u8; 32], RespostaDaIa>,
    vagas: Semaphore,
    prazo: Duration,
}

impl Default for SugestaoDeEscrita {
    fn default() -> Self {
        Self::nova(CHAMADAS_SIMULTANEAS, PRAZO_TOTAL)
    }
}

impl SugestaoDeEscrita {
    fn nova(vagas: usize, prazo: Duration) -> Self {
        Self {
            cache: moka::future::Cache::builder()
                .max_capacity(CAPACIDADE_DO_CACHE)
                .time_to_live(VALIDADE_DO_CACHE)
                .build(),
            vagas: Semaphore::new(vagas),
            prazo,
        }
    }

    pub async fn sugerir(
        &self,
        redator: &dyn Redator,
        limite: &dyn LimiteDeSugestao,
        tenant_id: Uuid,
        user_id: i32,
        preparo: &Preparo,
        texto: &str,
    ) -> Desfecho {
        if !preparo.disponivel || !preparo.ligada {
            return Desfecho::Desligada;
        }
        let texto = texto.trim();
        let caracteres = texto.chars().count();
        if caracteres < preparo.min_caracteres
            || caracteres > preparo.max_caracteres
            || texto.split_whitespace().count() < MINIMO_DE_PALAVRAS
        {
            return Desfecho::TamanhoInvalido;
        }

        let pedir = async {
            // Sem fila: quem digita não espera por vaga, e o pedido seguinte
            // vem na próxima pausa.
            let _vaga = self.vagas.try_acquire().map_err(|_| Falha::Indisponivel)?;
            conferir_limites(limite, tenant_id, user_id, preparo).await?;
            redator
                .sugerir(tenant_id, texto)
                .await
                .map_err(|_| Falha::Indisponivel)
        };
        // `or_try_insert_with` junta os pedidos iguais simultâneos e não guarda
        // falha.
        let entrada = self
            .cache
            .entry(chave(tenant_id, preparo, texto))
            .or_try_insert_with(pedir);
        match tokio::time::timeout(self.prazo, entrada).await {
            Ok(Ok(e)) => Desfecho::Respondida {
                do_cache: !e.is_fresh(),
                resposta: e.into_value(),
            },
            Ok(Err(falha)) => match *falha {
                Falha::Limite => Desfecho::Limite,
                Falha::Indisponivel => Desfecho::Indisponivel,
            },
            Err(_) => Desfecho::Indisponivel,
        }
    }
}

/// Minuto do atendente, hora e dia da empresa. Para no primeiro estourado: quem
/// digita rápido demais não gasta a cota da empresa.
async fn conferir_limites(
    limite: &dyn LimiteDeSugestao,
    tenant_id: Uuid,
    user_id: i32,
    preparo: &Preparo,
) -> Result<(), Falha> {
    let tenant = tenant_id.to_string();
    let usuario = format!("{tenant}:{user_id}");
    for (recurso, id, janela_s, teto) in [
        (
            "sugestao_min",
            &usuario,
            JANELA_MINUTO_S,
            preparo.teto_usuario_minuto,
        ),
        (
            "sugestao_hora",
            &tenant,
            JANELA_HORA_S,
            preparo.teto_tenant_hora,
        ),
        (
            "sugestao_dia",
            &tenant,
            JANELA_DIA_S,
            preparo.teto_tenant_dia,
        ),
    ] {
        let usados = limite
            .tentativa(recurso, id, janela_s)
            .await
            .ok_or(Falha::Indisponivel)?;
        if usados > teto {
            return Err(Falha::Limite);
        }
        // Uma vez por dia por empresa, ao chegar a 80% do teto.
        if recurso == "sugestao_dia" && usados == teto - teto / 5 {
            registrar_sugestao_teto_proximo(1);
            tracing::warn!(
                error_code = "SUGESTAO_TETO_PROXIMO",
                %tenant_id,
                teto,
                "empresa chegou a 80% do teto diário de sugestões de escrita"
            );
        }
    }
    Ok(())
}

/// Cada campo entra com o tamanho na frente: sem isso, partes diferentes
/// poderiam formar a mesma sequência.
fn chave(tenant_id: Uuid, preparo: &Preparo, texto: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    for parte in [
        tenant_id.as_bytes().as_slice(),
        preparo.llm_class.as_bytes(),
        preparo.modelo.as_bytes(),
        preparo.instrucao.as_bytes(),
        texto.as_bytes(),
    ] {
        hash.update((parte.len() as u64).to_le_bytes());
        hash.update(parte);
    }
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    const TEXTO: &str = "os adesivo fica pronto amanha";

    /// Responde sempre o mesmo e conta as chamadas.
    struct Ia {
        resposta: Result<RespostaDaIa, IaIndisponivel>,
        atraso: Duration,
        chamadas: AtomicUsize,
    }

    impl Ia {
        fn nova(resposta: Result<RespostaDaIa, IaIndisponivel>) -> Self {
            Self {
                resposta,
                atraso: Duration::ZERO,
                chamadas: AtomicUsize::new(0),
            }
        }
        fn boa() -> Self {
            Self::nova(Ok(RespostaDaIa::Sugerida(
                "Os adesivos ficam prontos amanhã.".into(),
            )))
        }
        fn lenta(ms: u64) -> Self {
            Self {
                atraso: Duration::from_millis(ms),
                ..Self::boa()
            }
        }
        fn chamadas(&self) -> usize {
            self.chamadas.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl Redator for Ia {
        async fn sugerir(&self, _t: Uuid, _texto: &str) -> Result<RespostaDaIa, IaIndisponivel> {
            self.chamadas.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(self.atraso).await;
            self.resposta.clone()
        }
    }

    #[derive(Default)]
    struct Limite {
        contagem: Mutex<HashMap<String, u64>>,
        fora: bool,
    }

    impl Limite {
        fn usados(&self, chave: &str) -> u64 {
            *self.contagem.lock().unwrap().get(chave).unwrap_or(&0)
        }
    }

    #[async_trait]
    impl LimiteDeSugestao for Limite {
        async fn tentativa(&self, recurso: &str, id: &str, _janela_s: u64) -> Option<u64> {
            if self.fora {
                return None;
            }
            let mut contagem = self.contagem.lock().unwrap();
            let n = contagem.entry(format!("{recurso}/{id}")).or_insert(0);
            *n += 1;
            Some(*n)
        }
    }

    fn preparo() -> Preparo {
        Preparo {
            disponivel: true,
            ligada: true,
            llm_class: "ChatGoogleGenerativeAI".into(),
            modelo: "gemini".into(),
            instrucao: String::new(),
            min_caracteres: 15,
            max_caracteres: 1_000,
            teto_usuario_minuto: 12,
            teto_tenant_hora: 300,
            teto_tenant_dia: 1_000,
        }
    }

    #[tokio::test]
    async fn desligada_ou_bloqueada_nunca_chama_a_ia() {
        let (s, ia, limite) = (SugestaoDeEscrita::default(), Ia::boa(), Limite::default());
        for (disponivel, ligada) in [(false, true), (true, false), (false, false)] {
            let p = Preparo {
                disponivel,
                ligada,
                ..preparo()
            };
            let d = s.sugerir(&ia, &limite, Uuid::nil(), 1, &p, TEXTO).await;
            assert_eq!(d, Desfecho::Desligada);
        }
        assert_eq!(ia.chamadas(), 0);
        assert!(limite.contagem.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn texto_fora_do_tamanho_nao_vai_a_ia() {
        let (s, ia, limite) = (SugestaoDeEscrita::default(), Ia::boa(), Limite::default());
        for texto in [
            "",
            "ok, obrigado",
            "duaspalavras compridas",
            "palavra ".repeat(200).as_str(),
        ] {
            let d = s
                .sugerir(&ia, &limite, Uuid::nil(), 1, &preparo(), texto)
                .await;
            assert_eq!(d, Desfecho::TamanhoInvalido, "{texto:?}");
        }
        assert_eq!(ia.chamadas(), 0);
    }

    #[tokio::test]
    async fn mesmo_texto_chama_a_ia_uma_vez_e_nao_gasta_limite_de_novo() {
        let (s, ia, limite) = (SugestaoDeEscrita::default(), Ia::boa(), Limite::default());
        let p = preparo();
        let um = s.sugerir(&ia, &limite, Uuid::nil(), 1, &p, TEXTO).await;
        // Espaço nas pontas não faz outro texto, e outro atendente da mesma
        // empresa aproveita.
        let dois = s
            .sugerir(&ia, &limite, Uuid::nil(), 2, &p, &format!(" {TEXTO} "))
            .await;
        assert_eq!((um.situacao(), um.do_cache()), ("sugerida", false));
        assert_eq!((dois.situacao(), dois.do_cache()), ("sugerida", true));
        assert_eq!(ia.chamadas(), 1);
        assert_eq!(limite.usados(&format!("sugestao_dia/{}", Uuid::nil())), 1);
    }

    #[tokio::test]
    async fn empresas_modelos_e_instrucoes_diferentes_nao_compartilham_cache() {
        let (s, ia, limite) = (SugestaoDeEscrita::default(), Ia::boa(), Limite::default());
        let base = preparo();
        let modelo = Preparo {
            modelo: "outro".into(),
            ..preparo()
        };
        let instrucao = Preparo {
            instrucao: "seja formal".into(),
            ..preparo()
        };
        for (tenant, p) in [
            (Uuid::from_u128(1), &base),
            (Uuid::from_u128(2), &base),
            (Uuid::from_u128(1), &modelo),
            (Uuid::from_u128(1), &instrucao),
        ] {
            let d = s.sugerir(&ia, &limite, tenant, 1, p, TEXTO).await;
            assert!(!d.do_cache());
        }
        assert_eq!(ia.chamadas(), 4);
    }

    #[tokio::test]
    async fn pedidos_iguais_simultaneos_viram_um_so() {
        let (s, ia, limite) = (
            SugestaoDeEscrita::default(),
            Ia::lenta(50),
            Limite::default(),
        );
        let p = preparo();
        let (a, b) = tokio::join!(
            s.sugerir(&ia, &limite, Uuid::nil(), 1, &p, TEXTO),
            s.sugerir(&ia, &limite, Uuid::nil(), 1, &p, TEXTO),
        );
        assert_eq!((a.situacao(), b.situacao()), ("sugerida", "sugerida"));
        assert_eq!(ia.chamadas(), 1);
    }

    #[tokio::test]
    async fn o_decimo_terceiro_pedido_do_minuto_volta_limite() {
        let (s, ia, limite) = (SugestaoDeEscrita::default(), Ia::boa(), Limite::default());
        let p = preparo();
        for i in 0..12 {
            let d = s
                .sugerir(&ia, &limite, Uuid::nil(), 1, &p, &format!("{TEXTO} {i}"))
                .await;
            assert_eq!(d.situacao(), "sugerida");
        }
        let d = s
            .sugerir(&ia, &limite, Uuid::nil(), 1, &p, &format!("{TEXTO} 13"))
            .await;
        assert_eq!(d, Desfecho::Limite);
        assert_eq!(ia.chamadas(), 12);
        // O pedido recusado no minuto não gastou a cota da empresa, e o colega
        // continua podendo pedir.
        assert_eq!(limite.usados(&format!("sugestao_dia/{}", Uuid::nil())), 12);
        let d = s
            .sugerir(&ia, &limite, Uuid::nil(), 2, &p, &format!("{TEXTO} 14"))
            .await;
        assert_eq!(d.situacao(), "sugerida");
    }

    #[tokio::test]
    async fn tetos_da_empresa_valem_para_todos_e_zero_impede() {
        for p in [
            Preparo {
                teto_tenant_hora: 1,
                ..preparo()
            },
            Preparo {
                teto_tenant_dia: 1,
                ..preparo()
            },
        ] {
            let (s, ia, limite) = (SugestaoDeEscrita::default(), Ia::boa(), Limite::default());
            let a = s.sugerir(&ia, &limite, Uuid::nil(), 1, &p, TEXTO).await;
            let b = s
                .sugerir(&ia, &limite, Uuid::nil(), 2, &p, &format!("{TEXTO} 2"))
                .await;
            assert_eq!((a.situacao(), b.situacao()), ("sugerida", "limite"));
        }
        let (s, ia, limite) = (SugestaoDeEscrita::default(), Ia::boa(), Limite::default());
        let p = Preparo {
            teto_tenant_dia: 0,
            ..preparo()
        };
        let d = s.sugerir(&ia, &limite, Uuid::nil(), 1, &p, TEXTO).await;
        assert_eq!(d, Desfecho::Limite);
        assert_eq!(ia.chamadas(), 0);
    }

    #[tokio::test]
    async fn redis_fora_do_ar_nao_sugere() {
        let (s, ia) = (SugestaoDeEscrita::default(), Ia::boa());
        let limite = Limite {
            fora: true,
            ..Default::default()
        };
        let d = s
            .sugerir(&ia, &limite, Uuid::nil(), 1, &preparo(), TEXTO)
            .await;
        assert_eq!(d, Desfecho::Indisponivel);
        assert_eq!(ia.chamadas(), 0);
    }

    #[tokio::test]
    async fn falha_nao_fica_no_cache_e_nao_e_repetida() {
        let (s, limite, p) = (SugestaoDeEscrita::default(), Limite::default(), preparo());
        let ruim = Ia::nova(Err(IaIndisponivel));
        let d = s.sugerir(&ruim, &limite, Uuid::nil(), 1, &p, TEXTO).await;
        assert_eq!(d, Desfecho::Indisponivel);
        assert_eq!(ruim.chamadas(), 1);

        let boa = Ia::boa();
        let d = s.sugerir(&boa, &limite, Uuid::nil(), 1, &p, TEXTO).await;
        assert_eq!((d.situacao(), d.do_cache()), ("sugerida", false));
    }

    #[tokio::test]
    async fn ia_lenta_volta_no_prazo() {
        let s = SugestaoDeEscrita::nova(8, Duration::from_millis(30));
        let (ia, limite) = (Ia::lenta(5_000), Limite::default());
        let inicio = std::time::Instant::now();
        let d = s
            .sugerir(&ia, &limite, Uuid::nil(), 1, &preparo(), TEXTO)
            .await;
        assert_eq!(d, Desfecho::Indisponivel);
        assert!(inicio.elapsed() < Duration::from_secs(2));
        assert_eq!(ia.chamadas(), 1);
    }

    #[tokio::test]
    async fn sem_vaga_nao_espera_nem_gasta_limite() {
        let s = SugestaoDeEscrita::nova(1, PRAZO_TOTAL);
        let (ia, limite, p) = (Ia::lenta(100), Limite::default(), preparo());
        let outro = format!("{TEXTO} cedo");
        let (a, b) = tokio::join!(
            s.sugerir(&ia, &limite, Uuid::nil(), 1, &p, TEXTO),
            s.sugerir(&ia, &limite, Uuid::nil(), 2, &p, &outro),
        );
        assert_eq!((a.situacao(), b.situacao()), ("sugerida", "indisponivel"));
        assert_eq!(limite.usados(&format!("sugestao_dia/{}", Uuid::nil())), 1);
    }

    #[test]
    fn debug_nao_mostra_a_sugestao() {
        let d = Desfecho::Respondida {
            resposta: RespostaDaIa::Sugerida("texto do atendente".into()),
            do_cache: false,
        };
        assert!(!format!("{d:?}").contains("atendente"));
    }
}
