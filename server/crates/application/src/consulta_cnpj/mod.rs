//! Consulta de CNPJ em fontes públicas gratuitas (plano 44, C1).
//!
//! O atendente digita o CNPJ, clica em "Buscar" e o cadastro do cliente é
//! preenchido com os dados públicos da empresa. Esta porta junta as peças que
//! protegem as fontes gratuitas (que podem bloquear o IP do servidor) e o
//! tenant (que não deve ver a consulta falhar por abuso de outro):
//!
//! - **cache** de 30 dias por CNPJ, compartilhado entre tenants (dado público
//!   da empresa não identifica quem consultou); "não encontrado" fica 1 dia;
//! - **limite** por tenant: 30 consultas por minuto e 300 por dia, contando só
//!   as que vão à fonte;
//! - "atualizar agora" ignora o cache no máximo **uma vez por CNPJ por dia**;
//! - **semáforo** global de 2 consultas simultâneas;
//! - **cascata** de fontes: a primeira que responder vence; "não encontrado"
//!   numa fonte passa à próxima (a CNPJá consulta a Receita em tempo real e
//!   acha empresa recém-aberta que a base mensal ainda não tem).
//!
//! O `application` não conhece nenhuma fonte por nome: os adaptadores ficam no
//! crate `infrastructure_cnpj`, registrados pelo `main` do `runtime_api` — o
//! mesmo molde do [`crate::pagamento`].
//!
//! LGPD: o CNPJ de empresário individual (MEI) identifica a pessoa. Nada aqui
//! loga o CNPJ; o limite de "atualizar agora" usa o SHA-256 dele como chave.

use std::sync::Arc;

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use uuid::Uuid;

pub use domain_clientes::cartao::CartaoCnpj;

/// Validade do cache de um CNPJ encontrado (30 dias): a base da Receita é
/// mensal.
pub const TTL_ENCONTRADO_S: u64 = 30 * 24 * 3600;
/// Validade do cache de "não encontrado" (1 dia): a empresa pode ter acabado
/// de abrir.
pub const TTL_NAO_ENCONTRADO_S: u64 = 24 * 3600;
/// Consultas à fonte por tenant por minuto.
pub const LIMITE_POR_MINUTO: u64 = 30;
/// Consultas à fonte por tenant por dia.
pub const LIMITE_POR_DIA: u64 = 300;
/// Consultas simultâneas às fontes, somando todos os tenants.
pub const CONSULTAS_SIMULTANEAS: usize = 2;

/// Por que uma fonte não respondeu. Qualquer variante passa à próxima fonte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroFonte {
    /// Timeout, 429, 5xx ou falha de rede.
    Indisponivel(String),
    /// A fonte respondeu algo que não dá para ler (mudou o formato?).
    RespostaInvalida(String),
}

/// Uma fonte pública de dados de CNPJ.
#[async_trait]
pub trait FonteCnpj: Send + Sync {
    /// Identificador estável, para métrica e cache (`brasilapi`).
    fn nome(&self) -> &'static str;
    /// Nome legível, para o texto das observações (`BrasilAPI`).
    fn rotulo(&self) -> &'static str;
    /// `Ok(None)` = a fonte respondeu que o CNPJ não existe nela.
    async fn consultar(&self, cnpj: &str) -> Result<Option<CartaoCnpj>, ErroFonte>;
}

/// O que fica no cache por CNPJ: o cartão (ou a ausência dele), a fonte e o
/// instante da consulta original.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResultadoConsulta {
    pub encontrado: bool,
    pub cartao: Option<CartaoCnpj>,
    /// `nome()` da fonte que respondeu.
    pub fonte: String,
    /// `rotulo()` da fonte, para as observações.
    pub fonte_rotulo: String,
    /// Milissegundos desde a época, da consulta à fonte (não da leitura do
    /// cache): é a data que a tela e as observações mostram.
    pub consultado_em: i64,
}

/// Cache dos resultados por CNPJ (no `data_redis`).
#[async_trait]
pub trait CacheCnpj: Send + Sync {
    /// `None` em cache miss ou com o Redis fora do ar.
    async fn obter(&self, cnpj: &str) -> Option<ResultadoConsulta>;
    /// Best-effort: falhar ao gravar só custa uma consulta a mais depois.
    async fn gravar(&self, cnpj: &str, resultado: &ResultadoConsulta, ttl_s: u64);
}

/// Contador de tentativas por janela (`RegisterRateLimitAttempt`).
#[async_trait]
pub trait LimiteCnpj: Send + Sync {
    /// Quantas vezes `recurso`/`id` foi usado na janela, contando esta.
    /// `None` quando o Redis não respondeu.
    async fn tentativa(&self, recurso: &str, id: &str, janela_s: u64) -> Option<u64>;
}

/// A resposta para a tela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RespostaConsulta {
    pub resultado: ResultadoConsulta,
    pub do_cache: bool,
}

/// O desfecho de uma consulta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoConsulta {
    /// Em caixa: o cartão é grande perto das outras variantes.
    Respondida(Box<RespostaConsulta>),
    /// O tenant passou do limite por minuto ou por dia.
    LimiteExcedido,
    /// Nenhuma fonte respondeu e não há cache: a tela pede o preenchimento
    /// manual.
    FontesIndisponiveis,
}

/// Uma tentativa de fonte, para métrica e span (sem o CNPJ).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TentativaFonte {
    pub fonte: &'static str,
    /// `encontrado`, `nao_encontrado`, `indisponivel` ou `invalida`.
    pub resultado: &'static str,
}

/// A consulta: fontes em cascata atrás de cache, limite e semáforo.
pub struct ConsultaCnpj {
    fontes: Vec<Arc<dyn FonteCnpj>>,
    semaforo: Arc<Semaphore>,
}

impl ConsultaCnpj {
    /// As fontes na ordem em que são tentadas.
    pub fn nova(fontes: Vec<Arc<dyn FonteCnpj>>) -> Self {
        Self {
            fontes,
            semaforo: Arc::new(Semaphore::new(CONSULTAS_SIMULTANEAS)),
        }
    }

    /// Quantas fontes estão registradas (zero = a busca nunca responde).
    pub fn quantidade_de_fontes(&self) -> usize {
        self.fontes.len()
    }

    /// Consulta o CNPJ (já normalizado e com DV válido).
    ///
    /// Devolve também as tentativas feitas nas fontes, para a métrica.
    pub async fn consultar(
        &self,
        cache: &dyn CacheCnpj,
        limite: &dyn LimiteCnpj,
        tenant_id: Uuid,
        cnpj: &str,
        atualizar: bool,
        agora_ms: i64,
    ) -> (DesfechoConsulta, Vec<TentativaFonte>) {
        let em_cache = cache.obter(cnpj).await;
        if let Some(r) = &em_cache {
            // "Atualizar agora" vai à fonte no máximo uma vez por CNPJ por dia;
            // sem resposta do contador, fica no cache (não arrisca a fonte).
            let pode_atualizar = atualizar
                && matches!(
                    limite.tentativa("cnpj_atualizar", &hash_do_cnpj(cnpj), 24 * 3600).await,
                    Some(n) if n <= 1
                );
            if !pode_atualizar {
                return (
                    DesfechoConsulta::Respondida(Box::new(RespostaConsulta {
                        resultado: r.clone(),
                        do_cache: true,
                    })),
                    Vec::new(),
                );
            }
        }

        // Só a consulta que vai à fonte conta no limite. Sem resposta do
        // contador, segue (falha aberta, como os demais limites da borda: o
        // limite contém abuso e não deve virar um ponto de falha a mais).
        let id_tenant = tenant_id.to_string();
        let por_minuto = limite.tentativa("cnpj_min", &id_tenant, 60).await;
        let por_dia = limite.tentativa("cnpj_dia", &id_tenant, 24 * 3600).await;
        if por_minuto.is_some_and(|n| n > LIMITE_POR_MINUTO)
            || por_dia.is_some_and(|n| n > LIMITE_POR_DIA)
        {
            return match em_cache {
                // Atualizar com o limite estourado: fica com o que já se tinha.
                Some(r) => (
                    DesfechoConsulta::Respondida(Box::new(RespostaConsulta {
                        resultado: r,
                        do_cache: true,
                    })),
                    Vec::new(),
                ),
                None => (DesfechoConsulta::LimiteExcedido, Vec::new()),
            };
        }

        let (achado, tentativas) = self.em_cascata(cnpj).await;
        let resultado = match achado {
            Achado::Cartao(cartao, fonte) => ResultadoConsulta {
                encontrado: true,
                cartao: Some(*cartao),
                fonte: fonte.nome().to_string(),
                fonte_rotulo: fonte.rotulo().to_string(),
                consultado_em: agora_ms,
            },
            Achado::NaoEncontrado(fonte) => ResultadoConsulta {
                encontrado: false,
                cartao: None,
                fonte: fonte.nome().to_string(),
                fonte_rotulo: fonte.rotulo().to_string(),
                consultado_em: agora_ms,
            },
            Achado::Nenhum => {
                // Todas as fontes falharam: o cache antigo ainda serve; sem
                // ele, a tela pede o preenchimento manual. Falha nunca é
                // gravada no cache (não envenena).
                return match em_cache {
                    Some(r) => (
                        DesfechoConsulta::Respondida(Box::new(RespostaConsulta {
                            resultado: r,
                            do_cache: true,
                        })),
                        tentativas,
                    ),
                    None => (DesfechoConsulta::FontesIndisponiveis, tentativas),
                };
            }
        };
        let ttl = if resultado.encontrado {
            TTL_ENCONTRADO_S
        } else {
            TTL_NAO_ENCONTRADO_S
        };
        cache.gravar(cnpj, &resultado, ttl).await;
        (
            DesfechoConsulta::Respondida(Box::new(RespostaConsulta {
                resultado,
                do_cache: false,
            })),
            tentativas,
        )
    }

    async fn em_cascata(&self, cnpj: &str) -> (Achado, Vec<TentativaFonte>) {
        // O semáforo só se fecha durante a ida às fontes; cache e limite não
        // esperam por ele. Fechado = o processo está desligando: nenhuma fonte.
        let Ok(_vaga) = self.semaforo.acquire().await else {
            return (Achado::Nenhum, Vec::new());
        };
        let mut tentativas = Vec::new();
        let mut nao_encontrado: Option<Arc<dyn FonteCnpj>> = None;
        for fonte in &self.fontes {
            match fonte.consultar(cnpj).await {
                Ok(Some(cartao)) => {
                    tentativas.push(TentativaFonte {
                        fonte: fonte.nome(),
                        resultado: "encontrado",
                    });
                    return (Achado::Cartao(Box::new(cartao), fonte.clone()), tentativas);
                }
                Ok(None) => {
                    tentativas.push(TentativaFonte {
                        fonte: fonte.nome(),
                        resultado: "nao_encontrado",
                    });
                    nao_encontrado.get_or_insert_with(|| fonte.clone());
                }
                Err(e) => {
                    let resultado = match e {
                        ErroFonte::Indisponivel(_) => "indisponivel",
                        ErroFonte::RespostaInvalida(_) => "invalida",
                    };
                    tracing::warn!(fonte = fonte.nome(), resultado, "fonte de CNPJ falhou");
                    tentativas.push(TentativaFonte {
                        fonte: fonte.nome(),
                        resultado,
                    });
                }
            }
        }
        match nao_encontrado {
            Some(f) => (Achado::NaoEncontrado(f), tentativas),
            None => (Achado::Nenhum, tentativas),
        }
    }
}

enum Achado {
    Cartao(Box<CartaoCnpj>, Arc<dyn FonteCnpj>),
    NaoEncontrado(Arc<dyn FonteCnpj>),
    Nenhum,
}

/// SHA-256 do CNPJ em hexadecimal: identificador opaco para o contador de
/// "atualizar agora" (o CNPJ de MEI identifica a pessoa e não vai em claro
/// para chave de limite).
pub fn hash_do_cnpj(cnpj: &str) -> String {
    format!("{:x}", Sha256::digest(cnpj.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    const CNPJ: &str = "00000000000191";

    struct Fonte {
        nome: &'static str,
        resposta: Result<Option<CartaoCnpj>, ErroFonte>,
        chamadas: AtomicUsize,
    }

    impl Fonte {
        fn nova(nome: &'static str, resposta: Result<Option<CartaoCnpj>, ErroFonte>) -> Arc<Self> {
            Arc::new(Self {
                nome,
                resposta,
                chamadas: AtomicUsize::new(0),
            })
        }
        fn chamadas(&self) -> usize {
            self.chamadas.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl FonteCnpj for Fonte {
        fn nome(&self) -> &'static str {
            self.nome
        }
        fn rotulo(&self) -> &'static str {
            "Rótulo"
        }
        async fn consultar(&self, _cnpj: &str) -> Result<Option<CartaoCnpj>, ErroFonte> {
            self.chamadas.fetch_add(1, Ordering::SeqCst);
            self.resposta.clone()
        }
    }

    #[derive(Default)]
    struct Cache {
        dados: Mutex<HashMap<String, (ResultadoConsulta, u64)>>,
    }

    #[async_trait]
    impl CacheCnpj for Cache {
        async fn obter(&self, cnpj: &str) -> Option<ResultadoConsulta> {
            self.dados.lock().unwrap().get(cnpj).map(|(r, _)| r.clone())
        }
        async fn gravar(&self, cnpj: &str, resultado: &ResultadoConsulta, ttl_s: u64) {
            self.dados
                .lock()
                .unwrap()
                .insert(cnpj.to_string(), (resultado.clone(), ttl_s));
        }
    }

    impl Cache {
        fn ttl(&self, cnpj: &str) -> Option<u64> {
            self.dados.lock().unwrap().get(cnpj).map(|(_, t)| *t)
        }
    }

    /// Contador em memória; `fora` simula o Redis sem resposta.
    #[derive(Default)]
    struct Limite {
        contagem: Mutex<HashMap<String, u64>>,
        fora: bool,
    }

    #[async_trait]
    impl LimiteCnpj for Limite {
        async fn tentativa(&self, recurso: &str, id: &str, _janela_s: u64) -> Option<u64> {
            if self.fora {
                return None;
            }
            let mut c = self.contagem.lock().unwrap();
            let n = c.entry(format!("{recurso}:{id}")).or_insert(0);
            *n += 1;
            Some(*n)
        }
    }

    /// As fontes como a consulta as recebe (`Arc<dyn FonteCnpj>`).
    fn fontes(lista: &[&Arc<Fonte>]) -> Vec<Arc<dyn FonteCnpj>> {
        lista
            .iter()
            .map(|f| Arc::clone(f) as Arc<dyn FonteCnpj>)
            .collect()
    }

    fn cartao() -> CartaoCnpj {
        CartaoCnpj {
            razao_social: "BANCO DO BRASIL SA".into(),
            situacao_cadastral: "ATIVA".into(),
            ..Default::default()
        }
    }

    fn respondida(d: DesfechoConsulta) -> RespostaConsulta {
        match d {
            DesfechoConsulta::Respondida(r) => *r,
            outro => panic!("esperava resposta, veio {outro:?}"),
        }
    }

    #[tokio::test]
    async fn primeira_fonte_que_responde_vence_e_vai_para_o_cache() {
        let a = Fonte::nova("a", Ok(Some(cartao())));
        let b = Fonte::nova("b", Ok(Some(CartaoCnpj::default())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a, &b]));
        let (cache, limite) = (Cache::default(), Limite::default());

        let (d, tentativas) = consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, false, 1_000)
            .await;
        let r = respondida(d);

        assert!(!r.do_cache);
        assert!(r.resultado.encontrado);
        assert_eq!(r.resultado.fonte, "a");
        assert_eq!(r.resultado.consultado_em, 1_000);
        assert_eq!(
            r.resultado.cartao.unwrap().razao_social,
            "BANCO DO BRASIL SA"
        );
        assert_eq!((a.chamadas(), b.chamadas()), (1, 0));
        assert_eq!(tentativas.len(), 1);
        assert_eq!(cache.ttl(CNPJ), Some(TTL_ENCONTRADO_S));
    }

    #[tokio::test]
    async fn fonte_fora_do_ar_passa_para_a_proxima() {
        let a = Fonte::nova("a", Err(ErroFonte::Indisponivel("timeout".into())));
        let b = Fonte::nova("b", Ok(Some(cartao())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a, &b]));

        let (d, tentativas) = consulta
            .consultar(
                &Cache::default(),
                &Limite::default(),
                Uuid::nil(),
                CNPJ,
                false,
                0,
            )
            .await;

        assert_eq!(respondida(d).resultado.fonte, "b");
        assert_eq!(
            tentativas,
            vec![
                TentativaFonte {
                    fonte: "a",
                    resultado: "indisponivel"
                },
                TentativaFonte {
                    fonte: "b",
                    resultado: "encontrado"
                },
            ]
        );
    }

    #[tokio::test]
    async fn nao_encontrado_tenta_as_demais_e_fica_um_dia_no_cache() {
        let a = Fonte::nova("a", Ok(None));
        let b = Fonte::nova("b", Err(ErroFonte::RespostaInvalida("x".into())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a, &b]));
        let cache = Cache::default();

        let (d, _) = consulta
            .consultar(&cache, &Limite::default(), Uuid::nil(), CNPJ, false, 0)
            .await;
        let r = respondida(d);

        assert!(!r.resultado.encontrado);
        assert_eq!(r.resultado.fonte, "a");
        assert_eq!(b.chamadas(), 1, "a próxima fonte também é perguntada");
        assert_eq!(cache.ttl(CNPJ), Some(TTL_NAO_ENCONTRADO_S));
    }

    #[tokio::test]
    async fn todas_as_fontes_fora_nao_grava_nada_e_pede_preenchimento_manual() {
        let a = Fonte::nova("a", Err(ErroFonte::Indisponivel("503".into())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a]));
        let cache = Cache::default();

        let (d, _) = consulta
            .consultar(&cache, &Limite::default(), Uuid::nil(), CNPJ, false, 0)
            .await;

        assert_eq!(d, DesfechoConsulta::FontesIndisponiveis);
        assert_eq!(cache.ttl(CNPJ), None, "falha não envenena o cache");
    }

    #[tokio::test]
    async fn segunda_consulta_vem_do_cache_com_a_data_original() {
        let a = Fonte::nova("a", Ok(Some(cartao())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a]));
        let (cache, limite) = (Cache::default(), Limite::default());

        consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, false, 1_000)
            .await;
        let (d, tentativas) = consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, false, 9_999)
            .await;
        let r = respondida(d);

        assert!(r.do_cache);
        assert_eq!(r.resultado.consultado_em, 1_000);
        assert_eq!(a.chamadas(), 1);
        assert!(tentativas.is_empty());
        // Cache não conta no limite: só a primeira foi contada.
        let contagem = limite.contagem.lock().unwrap();
        assert_eq!(contagem.get(&format!("cnpj_min:{}", Uuid::nil())), Some(&1));
    }

    #[tokio::test]
    async fn atualizar_ignora_o_cache_uma_vez_por_dia() {
        let a = Fonte::nova("a", Ok(Some(cartao())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a]));
        let (cache, limite) = (Cache::default(), Limite::default());

        consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, false, 1)
            .await;
        let (d1, _) = consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, true, 2)
            .await;
        let (d2, _) = consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, true, 3)
            .await;

        let r1 = respondida(d1);
        assert!(!r1.do_cache);
        assert_eq!(r1.resultado.consultado_em, 2);
        let r2 = respondida(d2);
        assert!(r2.do_cache, "a segunda atualização do dia fica no cache");
        assert_eq!(r2.resultado.consultado_em, 2);
        assert_eq!(a.chamadas(), 2);
        // A chave do limite de atualização é o hash, nunca o CNPJ em claro.
        let contagem = limite.contagem.lock().unwrap();
        assert!(contagem.keys().all(|k| !k.contains(CNPJ)));
    }

    #[tokio::test]
    async fn atualizar_sem_redis_fica_no_cache() {
        let a = Fonte::nova("a", Ok(Some(cartao())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a]));
        let cache = Cache::default();
        consulta
            .consultar(&cache, &Limite::default(), Uuid::nil(), CNPJ, false, 1)
            .await;

        let limite_fora = Limite {
            fora: true,
            ..Default::default()
        };
        let (d, _) = consulta
            .consultar(&cache, &limite_fora, Uuid::nil(), CNPJ, true, 2)
            .await;

        assert!(respondida(d).do_cache);
        assert_eq!(a.chamadas(), 1);
    }

    #[tokio::test]
    async fn limite_por_minuto_recusa_sem_ir_a_fonte() {
        let a = Fonte::nova("a", Ok(Some(cartao())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a]));
        let limite = Limite::default();
        limite
            .contagem
            .lock()
            .unwrap()
            .insert(format!("cnpj_min:{}", Uuid::nil()), LIMITE_POR_MINUTO);

        let (d, _) = consulta
            .consultar(&Cache::default(), &limite, Uuid::nil(), CNPJ, false, 0)
            .await;

        assert_eq!(d, DesfechoConsulta::LimiteExcedido);
        assert_eq!(a.chamadas(), 0);
    }

    #[tokio::test]
    async fn limite_por_dia_recusa_e_atualizar_estourado_devolve_o_cache() {
        let a = Fonte::nova("a", Ok(Some(cartao())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a]));
        let (cache, limite) = (Cache::default(), Limite::default());
        consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, false, 1)
            .await;
        limite
            .contagem
            .lock()
            .unwrap()
            .insert(format!("cnpj_dia:{}", Uuid::nil()), LIMITE_POR_DIA);

        let (com_cache, _) = consulta
            .consultar(&cache, &limite, Uuid::nil(), CNPJ, true, 2)
            .await;
        assert!(respondida(com_cache).do_cache);

        let (sem_cache, _) = consulta
            .consultar(&cache, &limite, Uuid::nil(), "11222333000181", false, 2)
            .await;
        assert_eq!(sem_cache, DesfechoConsulta::LimiteExcedido);
        assert_eq!(a.chamadas(), 1);
    }

    #[tokio::test]
    async fn limite_sem_redis_falha_aberto() {
        let a = Fonte::nova("a", Ok(Some(cartao())));
        let consulta = ConsultaCnpj::nova(fontes(&[&a]));
        let limite = Limite {
            fora: true,
            ..Default::default()
        };

        let (d, _) = consulta
            .consultar(&Cache::default(), &limite, Uuid::nil(), CNPJ, false, 0)
            .await;

        assert!(respondida(d).resultado.encontrado);
    }

    #[tokio::test]
    async fn sem_fontes_registradas_e_indisponivel() {
        let consulta = ConsultaCnpj::nova(Vec::new());
        assert_eq!(consulta.quantidade_de_fontes(), 0);
        let (d, _) = consulta
            .consultar(
                &Cache::default(),
                &Limite::default(),
                Uuid::nil(),
                CNPJ,
                false,
                0,
            )
            .await;
        assert_eq!(d, DesfechoConsulta::FontesIndisponiveis);
    }

    #[test]
    fn hash_do_cnpj_e_estavel_e_opaco() {
        let h = hash_do_cnpj(CNPJ);
        assert_eq!(h.len(), 64);
        assert_eq!(h, hash_do_cnpj(CNPJ));
        assert!(!h.contains(CNPJ));
    }
}
