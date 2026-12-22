//! Encaminhamento de mídia entre atendimentos em aberto.
//!
//! O arquivo é copiado no bucket (um objeto por destino) entre duas chamadas
//! daqui: [`preparar`], que valida e devolve as chaves de cópia, e [`gravar`],
//! que revalida tudo sob trava e grava os aceitos numa transação só. As chaves
//! derivam de (`action_id`, atendimento), então repetir o pedido reaproveita os
//! mesmos objetos em vez de criar outros.
//!
//! Nome, telefone, nome de arquivo, legenda, chave e texto da busca são dado
//! protegido: nenhum deles entra em span ou log.

use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::atendimentos::{AtendimentoRepository, PostgresAtendimentoRepository};
use super::mensagens::{
    remetente_e_de_saida, Mensagem, MensagemRepository, NovaMensagem, PostgresMensagemRepository,
    REMETENTE_ATENDENTE,
};
use crate::{errors::DbError, idempotencia, security::RequestContext};

/// Destinos por pedido, o mesmo limite do WhatsApp.
pub const MAX_DESTINOS: usize = 5;
/// Limite de caracteres da legenda no WhatsApp.
pub const MAX_LEGENDA: usize = 1024;
/// Teto de linhas da lista de destinos.
pub const MAX_LISTA: i64 = 50;

/// `metadados.selo_encaminhada`: a mensagem sai com o selo "Encaminhada" no
/// WhatsApp do contato. Fica na linha para o dead-letter remontar o envio mesmo
/// depois de a mensagem de origem ser apagada.
const METADADO_SELO: &str = "selo_encaminhada";

const ESCOPOS: &[&str] = &["atendimentos:write", "tenant:admin"];

const MOTIVO_SEM_ACESSO: &str = "Você não tem acesso a este atendimento";
const MOTIVO_ENCERRADO: &str = "O atendimento já foi encerrado";
const MOTIVO_SEM_CONEXAO: &str = "O contato não tem conexão de WhatsApp ativa";
const MOTIVO_ORIGEM: &str = "A mídia já está neste atendimento";
const MOTIVO_COPIA: &str = "Não foi possível copiar o arquivo";

/// Ritmo e volume dos envios encaminhados de um tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Politica {
    pub teto_por_hora: i64,
    pub intervalo_min_ms: i64,
    pub intervalo_max_ms: i64,
}

impl Default for Politica {
    fn default() -> Self {
        Self {
            teto_por_hora: 60,
            intervalo_min_ms: 3_000,
            intervalo_max_ms: 7_000,
        }
    }
}

impl Politica {
    /// Lê `SMARTCORE_ENCAMINHAMENTO_*`; valor ausente ou ilegível fica no padrão.
    pub fn do_ambiente() -> Self {
        Self::de(|chave| std::env::var(chave).ok())
    }

    fn de(ler: impl Fn(&str) -> Option<String>) -> Self {
        let padrao = Self::default();
        let numero = |chave: &str, padrao: i64| {
            ler(chave)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v >= 0)
                .unwrap_or(padrao)
        };
        let intervalo_min_ms = numero(
            "SMARTCORE_ENCAMINHAMENTO_INTERVALO_MIN_MS",
            padrao.intervalo_min_ms,
        );
        Self {
            teto_por_hora: numero("SMARTCORE_ENCAMINHAMENTO_TETO_HORA", padrao.teto_por_hora),
            intervalo_min_ms,
            intervalo_max_ms: numero(
                "SMARTCORE_ENCAMINHAMENTO_INTERVALO_MAX_MS",
                padrao.intervalo_max_ms,
            )
            .max(intervalo_min_ms),
        }
    }

    /// Intervalo sorteado entre o mínimo e o máximo.
    fn sortear_intervalo(&self) -> Duration {
        // Os 32 bits finais de um UUID v4 são aleatórios; evita trazer uma crate
        // de sorteio para um intervalo que não precisa de criptografia.
        let sorteio = i64::from(Uuid::new_v4().as_u128() as u32);
        let faixa = self.intervalo_max_ms - self.intervalo_min_ms + 1;
        Duration::milliseconds(self.intervalo_min_ms + sorteio % faixa)
    }
}

/// O que o atendente pediu.
#[derive(Debug, Clone)]
pub struct Pedido {
    pub mensagem_id: i32,
    /// Na ordem em que foram marcados: é a ordem de saída.
    pub atendimento_ids: Vec<i32>,
    pub legenda: String,
    pub action_id: Uuid,
}

/// Motivo que recusa o pedido inteiro. O texto vai pronto para a tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recusa {
    SemDestino,
    DestinosDemais,
    DestinoRepetido,
    LegendaLonga,
    ArquivoExpirado,
    TipoNaoAceito,
    Armazenamento,
    LimitePorHora,
}

impl std::fmt::Display for Recusa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SemDestino => "Escolha ao menos um atendimento",
            Self::DestinosDemais => "Escolha no máximo 5 atendimentos por vez",
            Self::DestinoRepetido => "O mesmo atendimento foi escolhido mais de uma vez",
            Self::LegendaLonga => "A legenda passa de 1.024 caracteres",
            Self::ArquivoExpirado => "O arquivo não está mais disponível",
            Self::TipoNaoAceito => "O WhatsApp não aceita encaminhar este tipo de arquivo",
            Self::Armazenamento => "Limite de armazenamento do plano atingido",
            Self::LimitePorHora => {
                "Limite de encaminhamentos por hora atingido. Tente de novo mais tarde"
            }
        })
    }
}

impl Pedido {
    pub fn validar(&self) -> Result<(), Recusa> {
        if self.atendimento_ids.is_empty() {
            return Err(Recusa::SemDestino);
        }
        if self.atendimento_ids.len() > MAX_DESTINOS {
            return Err(Recusa::DestinosDemais);
        }
        let unicos: std::collections::HashSet<_> = self.atendimento_ids.iter().collect();
        if unicos.len() != self.atendimento_ids.len() {
            return Err(Recusa::DestinoRepetido);
        }
        if self.legenda.chars().count() > MAX_LEGENDA {
            return Err(Recusa::LegendaLonga);
        }
        Ok(())
    }
}

/// O que aconteceu com um destino.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResultadoDoDestino {
    pub atendimento_id: i32,
    pub aceito: bool,
    /// 0 quando recusado.
    pub message_id: i32,
    pub motivo: String,
}

impl ResultadoDoDestino {
    fn recusado(atendimento_id: i32, motivo: &str) -> Self {
        Self {
            atendimento_id,
            aceito: false,
            message_id: 0,
            motivo: motivo.to_string(),
        }
    }
}

/// Cópia que a borda precisa pedir ao `data_storage` antes de gravar.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CopiaDeDestino {
    pub atendimento_id: i32,
    pub chave: String,
}

/// Resposta da primeira etapa.
#[derive(Debug, Clone)]
pub enum Preparacao {
    /// O mesmo `action_id` já foi gravado: nada a copiar.
    JaAplicado(Vec<ResultadoDoDestino>),
    Recusado(Recusa),
    Pronto {
        chave_origem: String,
        mimetype: String,
        copias: Vec<CopiaDeDestino>,
        recusados: Vec<ResultadoDoDestino>,
    },
}

/// Resposta da segunda etapa.
#[derive(Debug, Clone)]
pub enum Gravacao {
    Recusado(Recusa),
    Gravado {
        resultados: Vec<ResultadoDoDestino>,
        /// Conversa de origem quando algo foi gravado agora. `None` = repetição
        /// do mesmo pedido, ou nenhum aceito: não há o que auditar.
        gravado_de: Option<i32>,
    },
}

/// Mídia que sai para um contato: anexo comum ou cópia encaminhada.
#[derive(Debug, Clone)]
pub struct SaidaDeMidia<'a> {
    pub atendimento_id: i32,
    pub chave: &'a str,
    pub mimetype: &'a str,
    pub categoria: &'a str,
    pub nome_arquivo: &'a str,
    pub legenda: &'a str,
    pub is_ptt: bool,
    pub bytes: i64,
    pub encaminhamento: Option<DadosDoEncaminhamento>,
}

#[derive(Debug, Clone, Copy)]
pub struct DadosDoEncaminhamento {
    pub lote: Uuid,
    pub mensagem_origem: i32,
    /// Mostra "Encaminhada" no WhatsApp do contato.
    pub selo: bool,
    pub disponivel_em: DateTime<Utc>,
}

/// Bloco `midia` do evento `message.persisted`, que o worker transforma em
/// `SendWhatsappMedia`. O campo `encaminhada` só existe quando há selo: o envio
/// comum continua com o mesmo formato.
fn bloco_midia_do_evento(
    chave: &str,
    mimetype: &str,
    categoria: &str,
    nome_arquivo: &str,
    legenda: &str,
    is_ptt: bool,
    selo: bool,
) -> serde_json::Value {
    let mut bloco = serde_json::json!({
        "chave": chave,
        "mimetype": mimetype,
        "categoria": categoria,
        "nome_arquivo": nome_arquivo,
        // P2b: legenda própria, separada do `content`. Sem ela o `content` é o
        // nome do arquivo, e o worker mandaria "audio.m4a" como legenda.
        "legenda": legenda,
        "is_ptt": is_ptt,
    });
    if selo {
        bloco["encaminhada"] = serde_json::Value::Bool(true);
    }
    bloco
}

/// Remonta o bloco `midia` de uma mensagem já gravada (reprocessamento do
/// dead-letter). `None` quando a mensagem não tem anexo.
pub(super) fn bloco_midia_da_mensagem(m: &Mensagem) -> Option<serde_json::Value> {
    let chave = m.arquivo_midia.as_deref().filter(|c| !c.is_empty())?;
    let nome = m.nome_arquivo_midia.as_deref().unwrap_or_default();
    let marcado = |campo: &str| m.metadados.get(campo).and_then(|v| v.as_bool()) == Some(true);
    let categoria = match m.tipo.as_str() {
        "imageMessage" => "image",
        "audioMessage" => "audio",
        "videoMessage" => "video",
        _ => "document",
    };
    // Sem legenda, `conteudo` guarda o nome do arquivo.
    let legenda = if m.conteudo == nome {
        ""
    } else {
        m.conteudo.as_str()
    };
    Some(bloco_midia_do_evento(
        chave,
        m.mimetype_midia.as_deref().unwrap_or_default(),
        categoria,
        nome,
        legenda,
        marcado("ptt"),
        marcado(METADADO_SELO),
    ))
}

/// Grava uma mídia de saída: mensagem, ponteiro do objeto, uso de armazenamento
/// e evento no outbox, na transação do chamador. Exige acesso ao fluxo.
#[tracing::instrument(
    skip_all,
    fields(atendimento_id = saida.atendimento_id, categoria = saida.categoria, bytes = saida.bytes)
)]
pub async fn gravar_midia_de_saida(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    saida: SaidaDeMidia<'_>,
    traceparent: &str,
) -> Result<Mensagem, DbError> {
    let atendimento = PostgresAtendimentoRepository
        .buscar_por_id(tx, ctx, saida.atendimento_id)
        .await?
        .ok_or(DbError::NotFound)?;
    if let Some(fluxo_id) = atendimento.fluxo_atendimento_id {
        ctx.exigir_fluxo(fluxo_id)?;
    }

    // O tipo segue o vocabulário do WhatsApp, que é o que o worker manda adiante
    // e o que a v1 gravava — não uma taxonomia nossa.
    let tipo = match saida.categoria {
        "image" => "imageMessage",
        "audio" => "audioMessage",
        "video" => "videoMessage",
        _ => "documentMessage",
    };
    let selo = saida.encaminhamento.is_some_and(|e| e.selo);
    let mut metadados = serde_json::Map::new();
    if saida.is_ptt {
        metadados.insert("ptt".into(), true.into());
    }
    if selo {
        metadados.insert(METADADO_SELO.into(), true.into());
    }

    let msg = PostgresMensagemRepository
        .criar(
            tx,
            ctx,
            NovaMensagem {
                metadados: Some(serde_json::Value::Object(metadados)),
                ..NovaMensagem::nova(
                    saida.atendimento_id,
                    tipo,
                    // A legenda é o texto da bolha; sem ela, o nome do arquivo é
                    // o que o atendente vê no lugar do vazio.
                    if saida.legenda.trim().is_empty() {
                        saida.nome_arquivo
                    } else {
                        saida.legenda
                    },
                    REMETENTE_ATENDENTE,
                )
            },
        )
        .await?;

    // Ponteiro do objeto + metadados que a tela precisa para montar o player sem
    // baixar o arquivo.
    sqlx::query(
        r#"UPDATE oraculo_mensagem
              SET arquivo_midia = $3,
                  mimetype_midia = $4,
                  nome_arquivo_midia = $5,
                  tamanho_midia = $6,
                  encaminhamento_id = $7,
                  encaminhada_de_id = $8
            WHERE tenant_id = $1 AND id = $2"#,
    )
    .bind(ctx.tenant_id)
    .bind(msg.id)
    .bind(saida.chave)
    .bind(saida.mimetype)
    .bind(saida.nome_arquivo)
    .bind(saida.bytes)
    .bind(saida.encaminhamento.map(|e| e.lote))
    .bind(saida.encaminhamento.map(|e| e.mensagem_origem))
    .execute(&mut **tx)
    .await?;

    PostgresAtendimentoRepository
        .touch_last_message(tx, ctx, saida.atendimento_id)
        .await?;

    // Contabilidade de armazenamento na MESMA transação da mensagem: se fosse
    // depois, uma falha entre as duas deixaria bytes no bucket que o tenant
    // nunca pagaria.
    sqlx::query(
        r#"INSERT INTO tenants_storage_usage (tenant_id, total_bytes)
           VALUES ($1, $2)
           ON CONFLICT (tenant_id)
           DO UPDATE SET total_bytes = tenants_storage_usage.total_bytes + $2,
                         updated_at = NOW()"#,
    )
    .bind(ctx.tenant_id)
    .bind(saida.bytes)
    .execute(&mut **tx)
    .await?;

    let evento = serde_json::json!({
        "message_id": msg.id.to_string(),
        "sender_id": msg.remetente,
        "content": msg.conteudo,
        "timestamp": msg.timestamp.timestamp_millis(),
        // O worker precisa saber que é mídia para chamar SendWhatsappMedia em
        // vez de SendWhatsappMessage.
        "midia": bloco_midia_do_evento(
            saida.chave,
            saida.mimetype,
            saida.categoria,
            saida.nome_arquivo,
            saida.legenda,
            saida.is_ptt,
            selo,
        ),
    });
    sqlx::query(
        "INSERT INTO outbox (tenant_id, event_type, payload, traceparent, disponivel_em) \
         VALUES ($1, 'message.persisted', $2, $3, $4)",
    )
    .bind(ctx.tenant_id)
    .bind(serde_json::to_vec(&evento).map_err(|e| DbError::ConfigError(e.to_string()))?)
    .bind(traceparent)
    .bind(saida.encaminhamento.map(|e| e.disponivel_em))
    .execute(&mut **tx)
    .await?;

    Ok(msg)
}

/// A cota de armazenamento do plano comporta mais `bytes`? Plano sem teto
/// declarado (nulo ou 0) comporta sempre.
pub async fn cota_comporta(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: Uuid,
    bytes: i64,
) -> Result<bool, DbError> {
    let uso: Option<(i64, i64)> = sqlx::query_as(
        r#"SELECT COALESCE(u.total_bytes, 0), COALESCE(p.max_storage_bytes, 0)
             FROM tenants_tenant t
             LEFT JOIN tenants_storage_usage u ON u.tenant_id = t.id
             LEFT JOIN tenants_subscription s ON s.tenant_id = t.id
             LEFT JOIN tenants_plan p ON p.id = s.plan_id
            WHERE t.id = $1"#,
    )
    .bind(tenant_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(uso.is_none_or(|(usado, limite)| limite <= 0 || usado.saturating_add(bytes) <= limite))
}

/// Mensagem de origem já conferida: acesso, arquivo vivo e tipo aceito.
struct Origem {
    atendimento_id: i32,
    chave: String,
    mimetype: String,
    nome_arquivo: String,
    bytes: i64,
    is_ptt: bool,
    selo: bool,
}

#[derive(sqlx::FromRow)]
struct LinhaDaOrigem {
    atendimento_id: i32,
    fluxo_atendimento_id: Option<i32>,
    tipo: String,
    remetente: String,
    metadados: serde_json::Value,
    arquivo_midia: Option<String>,
    mimetype_midia: Option<String>,
    nome_arquivo_midia: Option<String>,
    tamanho_midia: Option<i64>,
    midia_purgada_em: Option<DateTime<Utc>>,
    encaminhamento_id: Option<Uuid>,
}

async fn carregar_origem(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    mensagem_id: i32,
) -> Result<Result<Origem, Recusa>, DbError> {
    let linha = sqlx::query_as::<_, LinhaDaOrigem>(
        r#"SELECT m.atendimento_id, a.fluxo_atendimento_id, m.tipo, m.remetente, m.metadados,
                  m.arquivo_midia, m.mimetype_midia, m.nome_arquivo_midia, m.tamanho_midia,
                  m.midia_purgada_em, m.encaminhamento_id
             FROM oraculo_mensagem m
             JOIN oraculo_atendimento a
               ON a.id = m.atendimento_id AND a.tenant_id = m.tenant_id
            WHERE m.tenant_id = $1 AND m.id = $2 AND a.excluido_em IS NULL"#,
    )
    .bind(ctx.tenant_id)
    .bind(mensagem_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DbError::NotFound)?;
    if let Some(fluxo_id) = linha.fluxo_atendimento_id {
        ctx.exigir_fluxo(fluxo_id)?;
    }

    let mimetype = linha.mimetype_midia.unwrap_or_default();
    if !tipo_encaminhavel(&linha.tipo, &mimetype) {
        return Ok(Err(Recusa::TipoNaoAceito));
    }
    let chave = match linha.arquivo_midia {
        Some(c) if !c.trim().is_empty() && linha.midia_purgada_em.is_none() => c,
        _ => return Ok(Err(Recusa::ArquivoExpirado)),
    };
    let nome_arquivo = linha
        .nome_arquivo_midia
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| nome_padrao(&mimetype).to_string());
    Ok(Ok(Origem {
        atendimento_id: linha.atendimento_id,
        chave,
        nome_arquivo,
        bytes: linha.tamanho_midia.unwrap_or(0).max(0),
        is_ptt: linha.tipo == "pttMessage"
            || linha.metadados.get("ptt").and_then(|v| v.as_bool()) == Some(true),
        // Material próprio sai sem selo; de terceiros, ou que já era
        // encaminhado, sai marcado.
        selo: !remetente_e_de_saida(&linha.remetente) || linha.encaminhamento_id.is_some(),
        mimetype,
    }))
}

fn mimetype_base(mimetype: &str) -> String {
    mimetype
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// O provedor só envia imagem jpeg/png/webp e vídeo mp4; figurinha não é mídia
/// encaminhável. Os demais tipos são conferidos pelo conteúdo no `data_storage`.
fn tipo_encaminhavel(tipo: &str, mimetype: &str) -> bool {
    if matches!(tipo, "sticker" | "stickerMessage") {
        return false;
    }
    let base = mimetype_base(mimetype);
    if base.starts_with("image/") {
        return matches!(base.as_str(), "image/jpeg" | "image/png" | "image/webp");
    }
    if base.starts_with("video/") {
        return base == "video/mp4";
    }
    !base.is_empty()
}

/// Nome para a mídia recebida sem nome (foto e áudio do WhatsApp).
fn nome_padrao(mimetype: &str) -> &'static str {
    match mimetype_base(mimetype).as_str() {
        "image/png" => "imagem.png",
        "image/webp" => "imagem.webp",
        m if m.starts_with("image/") => "imagem.jpg",
        "audio/mpeg" => "audio.mp3",
        "audio/mp4" | "audio/aac" => "audio.m4a",
        "audio/wav" | "audio/x-wav" => "audio.wav",
        "audio/webm" => "audio.webm",
        m if m.starts_with("audio/") => "audio.ogg",
        m if m.starts_with("video/") => "video.mp4",
        "application/pdf" => "documento.pdf",
        _ => "documento",
    }
}

/// Chave da cópia: um UUID com os 16 primeiros bytes do SHA-256 de
/// (`action_id`, atendimento). A mesma entrada dá sempre a mesma chave.
fn chave_da_copia(action_id: Uuid, atendimento_id: i32) -> String {
    let mut sha = Sha256::new();
    sha.update(action_id.as_bytes());
    sha.update(atendimento_id.to_be_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&sha.finalize()[..16]);
    format!(
        "outbound/{atendimento_id}/{}",
        uuid::Builder::from_custom_bytes(bytes).into_uuid()
    )
}

/// Avalia os destinos na ordem do pedido: `None` = pode receber.
///
/// Id inexistente, excluído, de outro tenant ou de fluxo sem acesso dão a mesma
/// resposta: dizer a diferença revelaria que o atendimento existe.
async fn avaliar_destinos(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    ids: &[i32],
    atendimento_origem: i32,
) -> Result<Vec<(i32, Option<&'static str>)>, DbError> {
    let linhas: Vec<(i32, String, Option<i32>, bool)> = sqlx::query_as(
        r#"SELECT a.id, a.status, a.fluxo_atendimento_id,
                  COALESCE(c.telefone, '') <> ''
                    AND conexao_do_contato(c.tenant_id, c.id) IS NOT NULL
             FROM oraculo_atendimento a
             JOIN oraculo_contato c
               ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
            WHERE a.tenant_id = $1 AND a.id = ANY($2)
              AND a.excluido_em IS NULL AND c.excluido_em IS NULL"#,
    )
    .bind(ctx.tenant_id)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?;

    Ok(ids
        .iter()
        .map(|id| {
            let motivo = match linhas.iter().find(|(linha, ..)| linha == id) {
                Some((_, _, fluxo, _)) if fluxo.is_some_and(|f| !ctx.has_flow_permission(f)) => {
                    Some(MOTIVO_SEM_ACESSO)
                }
                None => Some(MOTIVO_SEM_ACESSO),
                Some(_) if *id == atendimento_origem => Some(MOTIVO_ORIGEM),
                Some((_, status, ..)) if !status_em_aberto(status) => Some(MOTIVO_ENCERRADO),
                Some((.., false)) => Some(MOTIVO_SEM_CONEXAO),
                Some(_) => None,
            };
            (*id, motivo)
        })
        .collect())
}

fn status_em_aberto(status: &str) -> bool {
    matches!(status, "fila" | "em_atendimento" | "pendencia")
}

/// Resultado já gravado para este `action_id`, se houver.
async fn buscar_aplicado(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: Uuid,
    action_id: Uuid,
) -> Result<Option<Vec<ResultadoDoDestino>>, DbError> {
    let Some(valor) = idempotencia::buscar_acao_aplicada(tx, tenant_id, action_id).await? else {
        return Ok(None);
    };
    serde_json::from_value(valor)
        .map(Some)
        .map_err(|e| DbError::ConfigError(format!("resultado idempotente corrompido: {e}")))
}

/// Cota e teto por hora para mais `envios`, somando `bytes`.
async fn conferir_limites(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    politica: &Politica,
    envios: usize,
    bytes: i64,
) -> Result<Option<Recusa>, DbError> {
    if !cota_comporta(tx, ctx.tenant_id, bytes).await? {
        return Ok(Some(Recusa::Armazenamento));
    }
    let na_ultima_hora: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oraculo_mensagem \
          WHERE tenant_id = $1 AND encaminhamento_id IS NOT NULL \
            AND timestamp > NOW() - INTERVAL '1 hour'",
    )
    .bind(ctx.tenant_id)
    .fetch_one(&mut **tx)
    .await?;
    if na_ultima_hora + envios as i64 > politica.teto_por_hora {
        return Ok(Some(Recusa::LimitePorHora));
    }
    Ok(None)
}

/// Primeira etapa: confere origem, destinos, cota e teto, e diz o que copiar.
/// Não grava nada.
#[tracing::instrument(
    skip_all,
    fields(mensagem_id = pedido.mensagem_id, destinos = pedido.atendimento_ids.len())
)]
pub async fn preparar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    pedido: &Pedido,
    politica: &Politica,
) -> Result<Preparacao, DbError> {
    ctx.exigir_qualquer(ESCOPOS)?;
    if let Err(recusa) = pedido.validar() {
        return Ok(Preparacao::Recusado(recusa));
    }
    if let Some(resultados) = buscar_aplicado(tx, ctx.tenant_id, pedido.action_id).await? {
        return Ok(Preparacao::JaAplicado(resultados));
    }
    let origem = match carregar_origem(tx, ctx, pedido.mensagem_id).await? {
        Ok(origem) => origem,
        Err(recusa) => return Ok(Preparacao::Recusado(recusa)),
    };

    let mut copias = Vec::new();
    let mut recusados = Vec::new();
    for (id, motivo) in
        avaliar_destinos(tx, ctx, &pedido.atendimento_ids, origem.atendimento_id).await?
    {
        match motivo {
            Some(motivo) => recusados.push(ResultadoDoDestino::recusado(id, motivo)),
            None => copias.push(CopiaDeDestino {
                atendimento_id: id,
                chave: chave_da_copia(pedido.action_id, id),
            }),
        }
    }
    if !copias.is_empty() {
        let bytes = origem.bytes.saturating_mul(copias.len() as i64);
        if let Some(recusa) = conferir_limites(tx, ctx, politica, copias.len(), bytes).await? {
            return Ok(Preparacao::Recusado(recusa));
        }
    }
    Ok(Preparacao::Pronto {
        chave_origem: origem.chave,
        mimetype: origem.mimetype,
        copias,
        recusados,
    })
}

/// O que a conferência e a cópia no bucket constataram.
#[derive(Debug, Clone)]
pub struct Copiado {
    /// Categoria e tamanho lidos do objeto pelo `data_storage`.
    pub categoria: String,
    pub bytes: i64,
    /// Atendimentos cuja cópia deu certo.
    pub atendimento_ids: Vec<i32>,
}

/// Segunda etapa: revalida sob trava por tenant e grava os aceitos juntos.
#[tracing::instrument(
    skip_all,
    fields(
        mensagem_id = pedido.mensagem_id,
        destinos = pedido.atendimento_ids.len(),
        copiados = copiado.atendimento_ids.len()
    )
)]
pub async fn gravar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    pedido: &Pedido,
    copiado: &Copiado,
    politica: &Politica,
    traceparent: &str,
) -> Result<Gravacao, DbError> {
    ctx.exigir_qualquer(ESCOPOS)?;
    if let Err(recusa) = pedido.validar() {
        return Ok(Gravacao::Recusado(recusa));
    }
    // Um lote por vez no tenant: a trava é o que faz o mesmo `action_id` em
    // paralelo gravar uma vez só, e o intervalo e o teto valerem entre lotes.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("encaminhamento:{}", ctx.tenant_id))
        .execute(&mut **tx)
        .await?;

    if let Some(resultados) = buscar_aplicado(tx, ctx.tenant_id, pedido.action_id).await? {
        return Ok(Gravacao::Gravado {
            resultados,
            gravado_de: None,
        });
    }
    let origem = match carregar_origem(tx, ctx, pedido.mensagem_id).await? {
        Ok(origem) => origem,
        Err(recusa) => return Ok(Gravacao::Recusado(recusa)),
    };

    let destinos: Vec<(i32, Option<&'static str>)> =
        avaliar_destinos(tx, ctx, &pedido.atendimento_ids, origem.atendimento_id)
            .await?
            .into_iter()
            .map(|(id, motivo)| {
                let sem_copia = !copiado.atendimento_ids.contains(&id);
                (id, motivo.or(sem_copia.then_some(MOTIVO_COPIA)))
            })
            .collect();
    let aceitos = destinos.iter().filter(|(_, m)| m.is_none()).count();
    if aceitos > 0 {
        let bytes = copiado.bytes.saturating_mul(aceitos as i64);
        if let Some(recusa) = conferir_limites(tx, ctx, politica, aceitos, bytes).await? {
            return Ok(Gravacao::Recusado(recusa));
        }
    }

    // Relógio do banco: é o mesmo que o relay usa para decidir a hora.
    let (agora, ultimo): (DateTime<Utc>, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT clock_timestamp(), \
                (SELECT MAX(disponivel_em) FROM outbox \
                  WHERE tenant_id = $1 AND disponivel_em IS NOT NULL)",
    )
    .bind(ctx.tenant_id)
    .fetch_one(&mut **tx)
    .await?;
    let mut horario = ultimo
        .map(|u| u + politica.sortear_intervalo())
        .map_or(agora, |u| u.max(agora));

    // Áudio não leva legenda no WhatsApp.
    let legenda = if copiado.categoria == "audio" {
        ""
    } else {
        pedido.legenda.trim()
    };
    let mut resultados = Vec::with_capacity(destinos.len());
    for (id, motivo) in destinos {
        if let Some(motivo) = motivo {
            resultados.push(ResultadoDoDestino::recusado(id, motivo));
            continue;
        }
        let msg = gravar_midia_de_saida(
            tx,
            ctx,
            SaidaDeMidia {
                atendimento_id: id,
                chave: &chave_da_copia(pedido.action_id, id),
                mimetype: &origem.mimetype,
                categoria: &copiado.categoria,
                nome_arquivo: &origem.nome_arquivo,
                legenda,
                is_ptt: origem.is_ptt,
                bytes: copiado.bytes,
                encaminhamento: Some(DadosDoEncaminhamento {
                    lote: pedido.action_id,
                    mensagem_origem: pedido.mensagem_id,
                    selo: origem.selo,
                    disponivel_em: horario,
                }),
            },
            traceparent,
        )
        .await?;
        horario += politica.sortear_intervalo();
        resultados.push(ResultadoDoDestino {
            atendimento_id: id,
            aceito: true,
            message_id: msg.id,
            motivo: String::new(),
        });
    }

    // Sem aceito nada foi gravado: o mesmo pedido pode ser tentado de novo.
    if aceitos > 0 {
        let valor =
            serde_json::to_value(&resultados).map_err(|e| DbError::ConfigError(e.to_string()))?;
        idempotencia::registrar_acao_aplicada(tx, ctx.tenant_id, pedido.action_id, &valor).await?;
    }
    Ok(Gravacao::Gravado {
        resultados,
        gravado_de: (aceitos > 0).then_some(origem.atendimento_id),
    })
}

/// Atendimento em aberto que pode receber a mídia.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct DestinoDeEncaminhamento {
    pub atendimento_id: i32,
    pub contato_nome: String,
    pub contato_telefone: String,
    /// Chave do avatar no R2; a URL assinada é da borda.
    pub contato_foto_chave: String,
    pub status: String,
    pub atendente_nome: String,
    pub data_ultima_mensagem: DateTime<Utc>,
}

/// Texto literal para `LIKE`: `%`, `_` e a barra perdem o sentido especial.
fn escapar_like(texto: &str) -> String {
    let mut saida = String::with_capacity(texto.len());
    for c in texto.chars() {
        if matches!(c, '\\' | '%' | '_') {
            saida.push('\\');
        }
        saida.push(c);
    }
    saida
}

/// Padrões de telefone para o que foi digitado, com ou sem máscara, DDI e nono
/// dígito. Texto com letra é nome, não número.
fn padroes_de_telefone(busca: &str) -> Vec<String> {
    if busca.chars().any(char::is_alphabetic) {
        return Vec::new();
    }
    let digitos: String = busca.chars().filter(char::is_ascii_digit).collect();
    let digitos = digitos.trim_start_matches('0');
    if digitos.is_empty() {
        return Vec::new();
    }
    let mut formas = vec![digitos.to_string()];
    match digitos.len() {
        9 if digitos.starts_with('9') => formas.push(digitos[1..].to_string()),
        10 | 11 => formas.extend(domain_whatsapp::telefone::variantes(&format!(
            "55{digitos}"
        ))),
        12 | 13 => formas.extend(domain_whatsapp::telefone::variantes(digitos)),
        _ => {}
    }
    formas.into_iter().map(|f| format!("%{f}%")).collect()
}

/// Atendimentos em aberto dos fluxos que o usuário enxerga, os mais recentes
/// primeiro. A mídia de origem é conferida antes, para a tela avisar logo ao
/// abrir que o arquivo expirou ou que o tipo não é aceito.
#[tracing::instrument(skip_all, fields(mensagem_id = mensagem_id, limit = limit))]
pub async fn listar_destinos(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    mensagem_id: i32,
    busca: &str,
    limit: i64,
) -> Result<Result<Vec<DestinoDeEncaminhamento>, Recusa>, DbError> {
    ctx.exigir_qualquer(ESCOPOS)?;
    let origem = match carregar_origem(tx, ctx, mensagem_id).await? {
        Ok(origem) => origem,
        Err(recusa) => return Ok(Err(recusa)),
    };
    let busca = busca.trim();
    // `translate` no lugar de `unaccent`, que não está instalada no banco.
    let linhas = sqlx::query_as::<_, DestinoDeEncaminhamento>(
        r#"SELECT a.id AS atendimento_id,
                  COALESCE(NULLIF(TRIM(c.nome_contato), ''),
                           NULLIF(TRIM(c.nome_perfil_whatsapp), ''), '') AS contato_nome,
                  COALESCE(c.telefone, '') AS contato_telefone,
                  COALESCE(c.foto_perfil, '') AS contato_foto_chave,
                  a.status,
                  COALESCE(at.nome, '') AS atendente_nome,
                  COALESCE(a.data_ultima_mensagem, a.data_inicio) AS data_ultima_mensagem
             FROM oraculo_atendimento a
             JOIN oraculo_contato c
               ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
             LEFT JOIN oraculo_atendente at
               ON at.id = a.atendente_humano_id AND at.tenant_id = a.tenant_id
             CROSS JOIN LATERAL (
                   SELECT translate(lower(COALESCE(c.nome_contato, '')), $7, $8) AS nome,
                          translate(lower(COALESCE(c.nome_perfil_whatsapp, '')), $7, $8) AS perfil,
                          '%' || translate(lower($3), $7, $8) || '%' AS padrao
             ) n
            WHERE a.tenant_id = $1
              AND a.id <> $2
              AND a.status IN ('fila', 'em_atendimento', 'pendencia')
              AND a.excluido_em IS NULL AND c.excluido_em IS NULL
              AND ($5 OR a.fluxo_atendimento_id IS NULL OR a.fluxo_atendimento_id = ANY($6))
              AND ($3 = ''
                   OR n.nome LIKE n.padrao
                   OR n.perfil LIKE n.padrao
                   OR regexp_replace(COALESCE(c.telefone, ''), '\D', '', 'g') LIKE ANY($4))
            ORDER BY COALESCE(a.data_ultima_mensagem, a.data_inicio) DESC, a.id DESC
            LIMIT $9"#,
    )
    .bind(ctx.tenant_id)
    .bind(origem.atendimento_id)
    .bind(escapar_like(busca))
    .bind(padroes_de_telefone(busca))
    .bind(ctx.ve_todos_os_fluxos())
    .bind(&ctx.flow_permissions)
    .bind("áàâãäéèêëíìîïóòôõöúùûüçñÁÀÂÃÄÉÈÊËÍÌÎÏÓÒÔÕÖÚÙÛÜÇÑ")
    .bind("aaaaaeeeeiiiiooooouuuucnaaaaaeeeeiiiiooooouuuucn")
    .bind(limit.clamp(1, MAX_LISTA))
    .fetch_all(&mut **tx)
    .await?;
    Ok(Ok(linhas))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pedido(ids: Vec<i32>) -> Pedido {
        Pedido {
            mensagem_id: 1,
            atendimento_ids: ids,
            legenda: String::new(),
            action_id: Uuid::nil(),
        }
    }

    #[test]
    fn pedido_aceita_de_um_a_cinco_destinos_sem_repeticao() {
        assert!(pedido(vec![1]).validar().is_ok());
        assert!(pedido(vec![1, 2, 3, 4, 5]).validar().is_ok());
        assert_eq!(pedido(vec![]).validar(), Err(Recusa::SemDestino));
        assert_eq!(
            pedido(vec![1, 2, 3, 4, 5, 6]).validar(),
            Err(Recusa::DestinosDemais)
        );
        assert_eq!(pedido(vec![1, 1]).validar(), Err(Recusa::DestinoRepetido));
    }

    #[test]
    fn legenda_conta_caracteres_e_nao_bytes() {
        let com = |n: usize| Pedido {
            legenda: "ã".repeat(n),
            ..pedido(vec![1])
        };
        assert!(com(MAX_LEGENDA).validar().is_ok());
        assert_eq!(com(MAX_LEGENDA + 1).validar(), Err(Recusa::LegendaLonga));
    }

    #[test]
    fn so_encaminha_o_que_o_whatsapp_aceita() {
        assert!(tipo_encaminhavel("imagem", "image/jpeg"));
        assert!(tipo_encaminhavel("audio", "audio/ogg; codecs=opus"));
        assert!(tipo_encaminhavel("videoMessage", "video/mp4"));
        assert!(tipo_encaminhavel("documento", "application/pdf"));
        assert!(!tipo_encaminhavel("sticker", "image/webp"));
        assert!(!tipo_encaminhavel("imageMessage", "image/gif"));
        assert!(!tipo_encaminhavel("videoMessage", "video/webm"));
        assert!(!tipo_encaminhavel("video", "video/3gpp"));
        assert!(!tipo_encaminhavel("texto", ""));
    }

    #[test]
    fn chave_da_copia_e_estavel_e_muda_por_destino_e_por_lote() {
        let lote = Uuid::from_u128(7);
        let chave = chave_da_copia(lote, 12);
        assert_eq!(chave, chave_da_copia(lote, 12));
        assert_ne!(chave, chave_da_copia(lote, 13));
        assert_ne!(chave, chave_da_copia(Uuid::from_u128(8), 12));
        let resto = chave.strip_prefix("outbound/12/").expect("prefixo");
        assert!(Uuid::parse_str(resto).is_ok());
    }

    #[test]
    fn intervalo_sorteado_fica_na_faixa() {
        let p = Politica::default();
        for _ in 0..200 {
            let ms = p.sortear_intervalo().num_milliseconds();
            assert!((3_000..=7_000).contains(&ms), "{ms}");
        }
        let fixo = Politica {
            intervalo_min_ms: 0,
            intervalo_max_ms: 0,
            ..p
        };
        assert_eq!(fixo.sortear_intervalo().num_milliseconds(), 0);
    }

    #[test]
    fn politica_ignora_valor_ilegivel_e_nunca_inverte_a_faixa() {
        assert_eq!(Politica::de(|_| None), Politica::default());
        let p = Politica::de(|chave| match chave {
            "SMARTCORE_ENCAMINHAMENTO_TETO_HORA" => Some("lixo".into()),
            "SMARTCORE_ENCAMINHAMENTO_INTERVALO_MIN_MS" => Some("9000".into()),
            _ => None,
        });
        assert_eq!(p.teto_por_hora, 60);
        assert_eq!((p.intervalo_min_ms, p.intervalo_max_ms), (9_000, 9_000));
    }

    #[test]
    fn busca_por_telefone_aceita_mascara_ddi_e_nono_digito() {
        assert_eq!(
            padroes_de_telefone("(11) 98765-4321"),
            vec!["%11987654321%", "%5511987654321%", "%551187654321%"]
        );
        assert!(padroes_de_telefone("+55 11 8765-4321").contains(&"%5511987654321%".to_string()));
        assert_eq!(
            padroes_de_telefone("98765-4321"),
            vec!["%987654321%", "%87654321%"]
        );
        assert_eq!(padroes_de_telefone("4321"), vec!["%4321%"]);
        assert!(padroes_de_telefone("Loja 24").is_empty());
        assert!(padroes_de_telefone("").is_empty());
    }

    #[test]
    fn curinga_digitado_na_busca_vira_texto() {
        assert_eq!(escapar_like(r"50%_a\b"), r"50\%\_a\\b");
    }

    #[test]
    fn bloco_do_evento_so_leva_encaminhada_quando_ha_selo() {
        let comum = bloco_midia_do_evento("k", "image/png", "image", "a.png", "", false, false);
        assert!(comum.get("encaminhada").is_none());
        let selada = bloco_midia_do_evento("k", "image/png", "image", "a.png", "", false, true);
        assert_eq!(selada["encaminhada"], true);
    }

    fn mensagem(tipo: &str, conteudo: &str, metadados: serde_json::Value) -> Mensagem {
        serde_json::from_value(serde_json::json!({
            "id": 1,
            "tenant_id": Uuid::nil(),
            "atendimento_id": 1,
            "tipo": tipo,
            "conteudo": conteudo,
            "remetente": "atendente",
            "timestamp": "2026-12-22T10:00:00Z",
            "metadados": metadados,
            "respondida": false,
            "lido": true,
            "intent_detectado": {},
            "entidades_extraidas": {},
            "arquivo_midia": "outbound/1/x",
            "mimetype_midia": "image/png",
            "nome_arquivo_midia": "foto.png",
            "gerado_por_ia": false,
            "status_envio": "dead_letter",
        }))
        .expect("mensagem de teste")
    }

    /// O reprocessamento tem de sair igual ao primeiro envio.
    #[test]
    fn bloco_remontado_da_mensagem_e_igual_ao_do_primeiro_envio() {
        let m = mensagem(
            "imageMessage",
            "legenda",
            serde_json::json!({ METADADO_SELO: true }),
        );
        assert_eq!(
            bloco_midia_da_mensagem(&m),
            Some(bloco_midia_do_evento(
                "outbound/1/x",
                "image/png",
                "image",
                "foto.png",
                "legenda",
                false,
                true
            ))
        );
        // Sem legenda o conteúdo é o nome do arquivo, que não vira legenda.
        let sem = mensagem("documentMessage", "foto.png", serde_json::json!({}));
        assert_eq!(bloco_midia_da_mensagem(&sem).unwrap()["legenda"], "");
        let texto = Mensagem {
            arquivo_midia: None,
            ..mensagem("conversation", "oi", serde_json::json!({}))
        };
        assert!(bloco_midia_da_mensagem(&texto).is_none());
    }
}
