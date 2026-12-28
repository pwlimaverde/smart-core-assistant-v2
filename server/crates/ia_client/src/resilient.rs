//! Decorator de resiliência do `IaEngineClient`: prazo por função e uma repetição
//! só quando o motor nem recebeu o pedido. Nunca inventa uma resposta: esgotado,
//! devolve o erro ao chamador, e quem decide o texto de falha é a barreira de bot
//! em `main.rs`.

use async_trait::async_trait;
use std::time::Duration;

use crate::client::*;

fn env_ms(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

/// Um texto é a busca de uma conversa em andamento; vários, o lote do treinamento.
const PRAZO_EMBED_UM: Duration = Duration::from_secs(3);
const PRAZO_EMBED_LOTE: Duration = Duration::from_secs(30);
/// O motor desiste sozinho em 18 s; os 2 s a mais são para o erro dele chegar.
const PRAZO_RESPONDER: Duration = Duration::from_secs(20);
const PRAZO_ANALISE: Duration = Duration::from_secs(10);
const PRAZO_SENTIMENTO: Duration = Duration::from_secs(8);
const PRAZO_TESTAR_REGRA: Duration = Duration::from_secs(10);

/// `Unavailable` mais rápido que isto é conexão velha ou recusada: o motor não
/// começou a trabalhar, e repetir não paga a chamada de novo. Mais lento, ou prazo
/// esgotado, pode ter gasto o provedor.
const FALHA_IMEDIATA: Duration = Duration::from_secs(1);
const PAUSA_ANTES_DE_REPETIR: Duration = Duration::from_millis(500);

// O pior caso da resposta (embedding e resposta, cada um repetido no limite) tem de
// deixar mais da metade da janela do reprocessador para as outras RPCs do handler:
// passar dela responderia duas vezes ao cliente.
const _: () = assert!(
    2 * (FALHA_IMEDIATA.as_millis() + PAUSA_ANTES_DE_REPETIR.as_millis())
        + PRAZO_EMBED_UM.as_millis()
        + PRAZO_RESPONDER.as_millis()
        < 60_000
);

pub struct ResilientIaEngine<C: IaEngineClient> {
    inner: C,
    timeout_media: Duration,
    timeout_sugestao: Duration,
}

impl<C: IaEngineClient> ResilientIaEngine<C> {
    pub fn new(inner: C) -> Self {
        Self {
            inner,
            timeout_media: Duration::from_millis(env_ms(
                "SMARTCORE_IA_ENGINE_TIMEOUT_MEDIA_MS",
                75_000,
            )),
            timeout_sugestao: Duration::from_millis(env_ms(
                "SMARTCORE_IA_ENGINE_TIMEOUT_SUGESTAO_MS",
                4_000,
            )),
        }
    }
}

/// Uma tentativa, sob prazo.
async fn com_prazo<T>(
    prazo: Duration,
    chamada: impl std::future::Future<Output = Result<T, IaEngineError>>,
) -> Result<T, IaEngineError> {
    tokio::time::timeout(prazo, chamada)
        .await
        .unwrap_or(Err(IaEngineError::Timeout))
}

/// Como [`com_prazo`], repetindo uma vez a falha imediata de conexão.
async fn com_repeticao<T, F, Fut>(prazo: Duration, mut op: F) -> Result<T, IaEngineError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, IaEngineError>>,
{
    let inicio = tokio::time::Instant::now();
    match com_prazo(prazo, op()).await {
        Err(erro) if erro.retentavel() && inicio.elapsed() < FALHA_IMEDIATA => {
            tracing::warn!("ia_engine: conexão falhou; repetindo uma vez: {erro}");
            tokio::time::sleep(PAUSA_ANTES_DE_REPETIR).await;
            com_prazo(prazo, op()).await
        }
        resultado => resultado,
    }
}

#[async_trait]
impl<C: IaEngineClient> IaEngineClient for ResilientIaEngine<C> {
    /// Mídia é uma tentativa só: baixar e ler de novo custa caro, e quem repete é a
    /// reanálise agendada do worker.
    async fn transcribe(
        &self,
        req: TranscribeInput,
        traceparent: &str,
    ) -> Result<TranscribeOutput, IaEngineError> {
        com_prazo(self.timeout_media, self.inner.transcribe(req, traceparent)).await
    }

    /// B9 (N10 E5) — mesmo teto da mídia: baixar e ler um arquivo grande
    /// demora como transcrever.
    async fn extrair_texto_documento(
        &self,
        req: crate::client::ExtrairTextoInput,
        traceparent: &str,
    ) -> Result<crate::client::ExtrairTextoOutput, IaEngineError> {
        com_prazo(
            self.timeout_media,
            self.inner.extrair_texto_documento(req, traceparent),
        )
        .await
    }

    async fn interpret_media(
        &self,
        req: InterpretMediaInput,
        traceparent: &str,
    ) -> Result<InterpretMediaOutput, IaEngineError> {
        com_prazo(
            self.timeout_media,
            self.inner.interpret_media(req, traceparent),
        )
        .await
    }

    async fn analyse(
        &self,
        req: AnalyseInput,
        traceparent: &str,
    ) -> Result<AnalyseOutput, IaEngineError> {
        com_repeticao(PRAZO_ANALISE, || {
            self.inner.analyse(req.clone(), traceparent)
        })
        .await
    }

    async fn embed(
        &self,
        req: EmbedInput,
        traceparent: &str,
    ) -> Result<EmbedOutput, IaEngineError> {
        let prazo = if req.textos.len() == 1 {
            PRAZO_EMBED_UM
        } else {
            PRAZO_EMBED_LOTE
        };
        com_repeticao(prazo, || self.inner.embed(req.clone(), traceparent)).await
    }

    async fn responder(
        &self,
        req: ResponderInput,
        traceparent: &str,
    ) -> Result<ResponderOutput, IaEngineError> {
        com_repeticao(PRAZO_RESPONDER, || {
            self.inner.responder(req.clone(), traceparent)
        })
        .await
    }

    async fn sentimento(
        &self,
        req: SentimentoInput,
        traceparent: &str,
    ) -> Result<SentimentoOutput, IaEngineError> {
        com_repeticao(PRAZO_SENTIMENTO, || {
            self.inner.sentimento(req.clone(), traceparent)
        })
        .await
    }

    async fn testar_regra_transferencia(
        &self,
        req: TestarRegraInput,
        traceparent: &str,
    ) -> Result<TestarRegraOutput, IaEngineError> {
        com_repeticao(PRAZO_TESTAR_REGRA, || {
            self.inner
                .testar_regra_transferencia(req.clone(), traceparent)
        })
        .await
    }

    /// Sem repetição de propósito: sugestão atrasada não serve.
    async fn sugerir_escrita(
        &self,
        req: SugerirEscritaInput,
        traceparent: &str,
    ) -> Result<SugerirEscritaOutput, IaEngineError> {
        com_prazo(
            self.timeout_sugestao,
            self.inner.sugerir_escrita(req, traceparent),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// `EmbedInput` é o DTO mais simples da trait — usado para testar o
    /// decorator sem precisar montar os demais.
    fn embed_req() -> EmbedInput {
        EmbedInput {
            tenant_id: "t".to_string(),
            textos: vec!["oi".to_string()],
        }
    }

    #[tokio::test]
    async fn retenta_em_erro_transitorio_e_eventualmente_ok() {
        let chamadas = Arc::new(AtomicUsize::new(0));
        let chamadas_h = chamadas.clone();

        let mut mock = MockIaEngineClient::new();
        mock.expect_embed().times(2).returning(move |_, _| {
            let n = chamadas_h.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Err(IaEngineError::Unavailable("simulado".to_string()))
            } else {
                Ok(EmbedOutput {
                    embeddings: vec![vec![0.1, 0.2]],
                })
            }
        });

        let resiliente = ResilientIaEngine::new(mock);
        let resultado = resiliente.embed(embed_req(), "").await;
        assert!(resultado.is_ok());
        assert_eq!(chamadas.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn nao_retenta_erro_definitivo() {
        let mut mock = MockIaEngineClient::new();
        mock.expect_embed()
            .times(1)
            .returning(|_, _| Err(IaEngineError::Invalid("payload ruim".to_string())));

        let resiliente = ResilientIaEngine::new(mock);
        let resultado = resiliente.embed(embed_req(), "").await;
        assert!(matches!(resultado, Err(IaEngineError::Invalid(_))));
    }

    #[tokio::test]
    async fn esgota_tentativas_e_devolve_ultimo_erro() {
        let mut mock = MockIaEngineClient::new();
        mock.expect_embed()
            .times(2)
            .returning(|_, _| Err(IaEngineError::Unavailable("sempre fora".to_string())));

        let resiliente = ResilientIaEngine::new(mock);
        let resultado = resiliente.embed(embed_req(), "").await;
        assert!(matches!(resultado, Err(IaEngineError::Unavailable(_))));
    }

    #[tokio::test]
    async fn midia_nao_e_repetida_nem_quando_a_conexao_falha() {
        let mut mock = MockIaEngineClient::new();
        mock.expect_transcribe()
            .times(1)
            .returning(|_, _| Err(IaEngineError::Unavailable("fora".to_string())));

        let resultado = ResilientIaEngine::new(mock)
            .transcribe(TranscribeInput::default(), "")
            .await;
        assert!(matches!(resultado, Err(IaEngineError::Unavailable(_))));
    }

    /// Conta as chamadas e responde `Unavailable` depois de `demora`.
    async fn indisponivel_apos(demora: Duration) -> (usize, Duration, IaEngineError) {
        let chamadas = AtomicUsize::new(0);
        let inicio = tokio::time::Instant::now();
        let resultado: Result<(), _> = com_repeticao(PRAZO_RESPONDER, || {
            chamadas.fetch_add(1, Ordering::SeqCst);
            async move {
                tokio::time::sleep(demora).await;
                Err(IaEngineError::Unavailable("fora".to_string()))
            }
        })
        .await;
        (
            chamadas.load(Ordering::SeqCst),
            inicio.elapsed(),
            resultado.unwrap_err(),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn so_a_falha_imediata_e_repetida() {
        let (chamadas, _, _) = indisponivel_apos(Duration::from_millis(900)).await;
        assert_eq!(chamadas, 2);
        let (chamadas, _, _) = indisponivel_apos(Duration::from_millis(1_100)).await;
        assert_eq!(chamadas, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn prazo_esgotado_nao_e_repetido() {
        let (chamadas, total, erro) = indisponivel_apos(Duration::from_secs(60)).await;
        assert_eq!(chamadas, 1);
        assert!(matches!(erro, IaEngineError::Timeout));
        assert!(total >= PRAZO_RESPONDER && total < PRAZO_RESPONDER + FALHA_IMEDIATA);
    }

    #[tokio::test]
    async fn sugestao_de_escrita_nao_e_repetida() {
        let mut mock = MockIaEngineClient::new();
        mock.expect_sugerir_escrita()
            .times(1)
            .returning(|_, _| Err(IaEngineError::Unavailable("fora".to_string())));

        let resultado = ResilientIaEngine::new(mock)
            .sugerir_escrita(SugerirEscritaInput::default(), "")
            .await;
        assert!(matches!(resultado, Err(IaEngineError::Unavailable(_))));
    }

    #[test]
    fn debug_da_sugestao_nao_mostra_o_texto() {
        let entrada = SugerirEscritaInput {
            tenant_id: "t".into(),
            texto: "segredo".into(),
        };
        let saida = SugerirEscritaOutput {
            sugestao: "segredo".into(),
            ..Default::default()
        };
        assert!(!format!("{entrada:?}{saida:?}").contains("segredo"));
    }
}
