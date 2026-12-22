//! Encaminhamento de mensagens entre atendimentos em aberto.
//!
//! Um pedido leva uma ou várias mensagens da mesma conversa, de texto ou de
//! mídia, na ordem em que aconteceram. Texto vai como texto; cada arquivo é
//! copiado no bucket (um objeto por mensagem e destino) entre duas chamadas
//! daqui: [`preparar`], que valida e devolve as chaves de cópia, e [`gravar`],
//! que revalida tudo sob trava e grava os aceitos numa transação só. As chaves
//! derivam de (`action_id`, mensagem, atendimento), então repetir o pedido
//! reaproveita os mesmos objetos em vez de criar outros.
//!
//! Um destino recebe a seleção inteira ou nada: conversa pela metade perderia o
//! sentido sem que ninguém percebesse.
//!
//! Nome, telefone, nome de arquivo, legenda, texto da mensagem, chave e texto da
//! busca são dado protegido: nenhum deles entra em span ou log.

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
/// Mensagens por pedido: metade do teto padrão por hora, para uma seleção
/// grande ainda caber em dois atendimentos.
pub const MAX_MENSAGENS: usize = 30;
/// Limite de caracteres da legenda no WhatsApp.
pub const MAX_LEGENDA: usize = 1024;
/// Teto de linhas da lista de destinos.
pub const MAX_LISTA: i64 = 50;

/// `metadados.selo_encaminhada`: a mensagem sai com o selo "Encaminhada" no
/// WhatsApp do contato. Fica na linha para o dead-letter remontar o envio mesmo
/// depois de a mensagem de origem ser apagada.
pub(super) const METADADO_SELO: &str = "selo_encaminhada";

const ESCOPOS: &[&str] = &["atendimentos:write", "tenant:admin"];

const MOTIVO_SEM_ACESSO: &str = "Você não tem acesso a este atendimento";
const MOTIVO_ENCERRADO: &str = "O atendimento já foi encerrado";
const MOTIVO_SEM_CONEXAO: &str = "O contato não tem conexão de WhatsApp ativa";
const MOTIVO_ORIGEM: &str = "A mensagem já está neste atendimento";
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
    /// Todas da mesma conversa. Saem na ordem em que aconteceram, não na ordem
    /// em que foram marcadas.
    pub mensagem_ids: Vec<i32>,
    /// Na ordem em que foram marcados: é a ordem de saída.
    pub atendimento_ids: Vec<i32>,
    /// `Some` = uma mídia só, com esta legenda no lugar da original. `None` =
    /// cada mensagem leva o texto ou a legenda que já tem.
    pub legenda: Option<String>,
    pub action_id: Uuid,
}

/// Motivo que recusa o pedido inteiro. O texto vai pronto para a tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recusa {
    SemMensagem,
    MensagensDemais,
    MensagemRepetida,
    ConversasDiferentes,
    SemDestino,
    DestinosDemais,
    DestinoRepetido,
    LegendaLonga,
    ArquivoExpirado,
    TipoNaoAceito,
    /// Os dois anteriores quando o pedido tem mais de uma mensagem.
    ArquivoExpiradoNaSelecao,
    TipoNaoAceitoNaSelecao,
    Armazenamento,
    /// Não cabe no teto nem com a hora vazia: esperar não resolve.
    EnviosDemais {
        envios: i64,
        teto: i64,
    },
    LimitePorHora,
}

impl Recusa {
    /// Com várias mensagens, o texto tem de dizer que o problema é de uma delas.
    fn na_selecao(self) -> Self {
        match self {
            Self::ArquivoExpirado => Self::ArquivoExpiradoNaSelecao,
            Self::TipoNaoAceito => Self::TipoNaoAceitoNaSelecao,
            outra => outra,
        }
    }
}

impl std::fmt::Display for Recusa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let texto = match self {
            Self::EnviosDemais { envios, teto } => {
                return write!(
                    f,
                    "A seleção soma {envios} envios e o limite é de {teto} por hora. \
                     Escolha menos mensagens ou menos atendimentos"
                )
            }
            Self::SemMensagem => "Escolha ao menos uma mensagem",
            Self::MensagensDemais => "Escolha no máximo 30 mensagens por vez",
            Self::MensagemRepetida => "A mesma mensagem foi escolhida mais de uma vez",
            Self::ConversasDiferentes => "Escolha mensagens de uma conversa só",
            Self::SemDestino => "Escolha ao menos um atendimento",
            Self::DestinosDemais => "Escolha no máximo 5 atendimentos por vez",
            Self::DestinoRepetido => "O mesmo atendimento foi escolhido mais de uma vez",
            Self::LegendaLonga => "A legenda passa de 1.024 caracteres",
            Self::ArquivoExpirado => "O arquivo não está mais disponível",
            Self::TipoNaoAceito => "O WhatsApp não aceita encaminhar este tipo de arquivo",
            Self::ArquivoExpiradoNaSelecao => {
                "Um dos arquivos selecionados não está mais disponível. \
                 Desmarque-o e tente de novo"
            }
            Self::TipoNaoAceitoNaSelecao => {
                "Uma das mensagens selecionadas não pode ser encaminhada pelo WhatsApp. \
                 Desmarque-a e tente de novo"
            }
            Self::Armazenamento => "Limite de armazenamento do plano atingido",
            Self::LimitePorHora => {
                "Limite de encaminhamentos por hora atingido. Tente de novo mais tarde"
            }
        };
        f.write_str(texto)
    }
}

impl Pedido {
    pub fn validar(&self) -> Result<(), Recusa> {
        if self.mensagem_ids.is_empty() {
            return Err(Recusa::SemMensagem);
        }
        // Legenda trocada só existe para uma mídia por vez.
        if self.mensagem_ids.len() > MAX_MENSAGENS
            || (self.legenda.is_some() && self.mensagem_ids.len() > 1)
        {
            return Err(Recusa::MensagensDemais);
        }
        if tem_repetido(&self.mensagem_ids) {
            return Err(Recusa::MensagemRepetida);
        }
        if self.atendimento_ids.is_empty() {
            return Err(Recusa::SemDestino);
        }
        if self.atendimento_ids.len() > MAX_DESTINOS {
            return Err(Recusa::DestinosDemais);
        }
        if tem_repetido(&self.atendimento_ids) {
            return Err(Recusa::DestinoRepetido);
        }
        if self
            .legenda
            .as_ref()
            .is_some_and(|l| l.chars().count() > MAX_LEGENDA)
        {
            return Err(Recusa::LegendaLonga);
        }
        Ok(())
    }
}

fn tem_repetido(ids: &[i32]) -> bool {
    let unicos: std::collections::HashSet<_> = ids.iter().collect();
    unicos.len() != ids.len()
}

/// O que aconteceu com um destino.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResultadoDoDestino {
    pub atendimento_id: i32,
    pub aceito: bool,
    /// A primeira mensagem criada; 0 quando recusado.
    pub message_id: i32,
    /// Todas as criadas, na ordem de saída. Falta nos resultados guardados antes
    /// do encaminhamento de várias mensagens.
    #[serde(default)]
    pub message_ids: Vec<i32>,
    pub motivo: String,
}

impl ResultadoDoDestino {
    fn recusado(atendimento_id: i32, motivo: &str) -> Self {
        Self {
            atendimento_id,
            aceito: false,
            message_id: 0,
            message_ids: Vec::new(),
            motivo: motivo.to_string(),
        }
    }
}

/// Arquivo de origem que a borda precisa conferir no `data_storage`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MidiaDeOrigem {
    pub mensagem_id: i32,
    pub chave: String,
    pub mimetype: String,
}

/// Cópia que a borda precisa pedir ao `data_storage` antes de gravar.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CopiaDeDestino {
    pub mensagem_id: i32,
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
        /// Vazio quando a seleção só tem texto.
        midias: Vec<MidiaDeOrigem>,
        copias: Vec<CopiaDeDestino>,
        /// Destinos que podem receber.
        aceitos: Vec<i32>,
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
    publicar_no_outbox(
        tx,
        ctx,
        &evento,
        traceparent,
        saida.encaminhamento.map(|e| e.disponivel_em),
    )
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

/// Grava um texto encaminhado e o evento de envio, na transação do chamador. O
/// acesso ao fluxo é conferido por quem avaliou o destino.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
async fn gravar_texto_encaminhado(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    texto: &str,
    dados: DadosDoEncaminhamento,
    traceparent: &str,
) -> Result<Mensagem, DbError> {
    let mut metadados = serde_json::Map::new();
    if dados.selo {
        metadados.insert(METADADO_SELO.into(), true.into());
    }
    let msg = PostgresMensagemRepository
        .criar(
            tx,
            ctx,
            NovaMensagem {
                metadados: Some(serde_json::Value::Object(metadados)),
                ..NovaMensagem::nova(atendimento_id, "texto", texto, REMETENTE_ATENDENTE)
            },
        )
        .await?;
    sqlx::query(
        r#"UPDATE oraculo_mensagem
              SET encaminhamento_id = $3, encaminhada_de_id = $4
            WHERE tenant_id = $1 AND id = $2"#,
    )
    .bind(ctx.tenant_id)
    .bind(msg.id)
    .bind(dados.lote)
    .bind(dados.mensagem_origem)
    .execute(&mut **tx)
    .await?;
    PostgresAtendimentoRepository
        .touch_last_message(tx, ctx, atendimento_id)
        .await?;

    let mut evento = serde_json::json!({
        "message_id": msg.id.to_string(),
        "sender_id": msg.remetente,
        "content": msg.conteudo,
        "timestamp": msg.timestamp.timestamp_millis(),
    });
    if dados.selo {
        evento["encaminhada"] = serde_json::Value::Bool(true);
    }
    publicar_no_outbox(tx, ctx, &evento, traceparent, Some(dados.disponivel_em)).await?;
    Ok(msg)
}

/// Põe um `message.persisted` no outbox; `disponivel_em` nulo sai já.
async fn publicar_no_outbox(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    evento: &serde_json::Value,
    traceparent: &str,
    disponivel_em: Option<DateTime<Utc>>,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO outbox (tenant_id, event_type, payload, traceparent, disponivel_em) \
         VALUES ($1, 'message.persisted', $2, $3, $4)",
    )
    .bind(ctx.tenant_id)
    .bind(serde_json::to_vec(evento).map_err(|e| DbError::ConfigError(e.to_string()))?)
    .bind(traceparent)
    .bind(disponivel_em)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Mensagem de origem já conferida: acesso, arquivo vivo e tipo aceito.
struct Origem {
    mensagem_id: i32,
    atendimento_id: i32,
    selo: bool,
    conteudo: ConteudoDaOrigem,
}

enum ConteudoDaOrigem {
    Texto(String),
    Midia(MidiaDaOrigem),
}

struct MidiaDaOrigem {
    chave: String,
    mimetype: String,
    nome_arquivo: String,
    legenda: String,
    bytes: i64,
    is_ptt: bool,
}

impl Origem {
    fn midia(&self) -> Option<&MidiaDaOrigem> {
        match &self.conteudo {
            ConteudoDaOrigem::Midia(midia) => Some(midia),
            ConteudoDaOrigem::Texto(_) => None,
        }
    }
}

#[derive(sqlx::FromRow)]
struct LinhaDaOrigem {
    id: i32,
    atendimento_id: i32,
    fluxo_atendimento_id: Option<i32>,
    tipo: String,
    conteudo: String,
    remetente: String,
    metadados: serde_json::Value,
    arquivo_midia: Option<String>,
    mimetype_midia: Option<String>,
    nome_arquivo_midia: Option<String>,
    tamanho_midia: Option<i64>,
    midia_purgada_em: Option<DateTime<Utc>>,
    encaminhamento_id: Option<Uuid>,
}

/// Carrega as mensagens de origem na ordem da conversa. Id inexistente derruba o
/// pedido: encaminhar menos do que foi marcado, sem avisar, seria pior.
async fn carregar_origens(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    mensagem_ids: &[i32],
) -> Result<Result<Vec<Origem>, Recusa>, DbError> {
    let linhas = sqlx::query_as::<_, LinhaDaOrigem>(
        r#"SELECT m.id, m.atendimento_id, a.fluxo_atendimento_id, m.tipo, m.conteudo,
                  m.remetente, m.metadados,
                  m.arquivo_midia, m.mimetype_midia, m.nome_arquivo_midia, m.tamanho_midia,
                  m.midia_purgada_em, m.encaminhamento_id
             FROM oraculo_mensagem m
             JOIN oraculo_atendimento a
               ON a.id = m.atendimento_id AND a.tenant_id = m.tenant_id
            WHERE m.tenant_id = $1 AND m.id = ANY($2) AND a.excluido_em IS NULL
            ORDER BY m.timestamp, m.id"#,
    )
    .bind(ctx.tenant_id)
    .bind(mensagem_ids)
    .fetch_all(&mut **tx)
    .await?;
    if linhas.is_empty() || linhas.len() != mensagem_ids.len() {
        return Err(DbError::NotFound);
    }
    // A permissão vem antes de qualquer motivo que descreva a conversa.
    for linha in &linhas {
        if let Some(fluxo_id) = linha.fluxo_atendimento_id {
            ctx.exigir_fluxo(fluxo_id)?;
        }
    }
    if linhas
        .iter()
        .any(|l| l.atendimento_id != linhas[0].atendimento_id)
    {
        return Ok(Err(Recusa::ConversasDiferentes));
    }

    let varias = linhas.len() > 1;
    Ok(linhas
        .into_iter()
        .map(origem_da_linha)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|recusa| if varias { recusa.na_selecao() } else { recusa }))
}

/// Origens de um pedido. Legenda trocada só existe para mídia.
async fn origens_do_pedido(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    pedido: &Pedido,
) -> Result<Result<Vec<Origem>, Recusa>, DbError> {
    let origens = carregar_origens(tx, ctx, &pedido.mensagem_ids).await?;
    Ok(origens.and_then(|origens| {
        if pedido.legenda.is_some() && origens.iter().any(|o| o.midia().is_none()) {
            Err(Recusa::TipoNaoAceito)
        } else {
            Ok(origens)
        }
    }))
}

fn origem_da_linha(linha: LinhaDaOrigem) -> Result<Origem, Recusa> {
    // Material próprio sai sem selo; de terceiros, ou que já era encaminhado, sai
    // marcado.
    let selo = !remetente_e_de_saida(&linha.remetente) || linha.encaminhamento_id.is_some();
    let conteudo = if e_texto(&linha.tipo) {
        if linha.conteudo.trim().is_empty() {
            return Err(Recusa::TipoNaoAceito);
        }
        ConteudoDaOrigem::Texto(linha.conteudo)
    } else {
        let mimetype = linha.mimetype_midia.unwrap_or_default();
        if !tipo_encaminhavel(&linha.tipo, &mimetype) {
            return Err(Recusa::TipoNaoAceito);
        }
        let chave = match linha.arquivo_midia {
            Some(c) if !c.trim().is_empty() && linha.midia_purgada_em.is_none() => c,
            _ => return Err(Recusa::ArquivoExpirado),
        };
        let nome = linha.nome_arquivo_midia.unwrap_or_default();
        ConteudoDaOrigem::Midia(MidiaDaOrigem {
            chave,
            legenda: legenda_original(&linha.conteudo, &nome),
            nome_arquivo: if nome.trim().is_empty() {
                nome_padrao(&mimetype).to_string()
            } else {
                nome
            },
            bytes: linha.tamanho_midia.unwrap_or(0).max(0),
            is_ptt: linha.tipo == "pttMessage"
                || linha.metadados.get("ptt").and_then(|v| v.as_bool()) == Some(true),
            mimetype,
        })
    };
    Ok(Origem {
        mensagem_id: linha.id,
        atendimento_id: linha.atendimento_id,
        selo,
        conteudo,
    })
}

/// Tipos que a conversa grava para texto puro: o da ingestão, o do app e os
/// nomes do WhatsApp.
fn e_texto(tipo: &str) -> bool {
    matches!(
        tipo,
        "texto" | "text" | "conversation" | "extendedTextMessage"
    )
}

/// Legenda de uma mídia gravada. Sem legenda, `conteudo` guarda o nome do
/// arquivo; mídia antiga ainda traz ali o link da CDN.
fn legenda_original(conteudo: &str, nome_arquivo: &str) -> String {
    let texto = conteudo.trim();
    if texto == nome_arquivo.trim() || texto.starts_with("http") {
        String::new()
    } else {
        texto.to_string()
    }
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
/// (`action_id`, mensagem, atendimento). A mesma entrada dá sempre a mesma chave.
fn chave_da_copia(action_id: Uuid, mensagem_id: i32, atendimento_id: i32) -> String {
    let mut sha = Sha256::new();
    sha.update(action_id.as_bytes());
    sha.update(mensagem_id.to_be_bytes());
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
                  COALESCE(a.telefone_conversa, c.telefone, '') <> ''
                    AND conexao_da_conversa(c.tenant_id, c.id,
                                            COALESCE(a.telefone_conversa, c.telefone)) IS NOT NULL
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

/// Cota e teto por hora para mais `envios`, somando `bytes`. Cada mensagem conta
/// uma vez por destino.
async fn conferir_limites(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    politica: &Politica,
    envios: usize,
    bytes: i64,
) -> Result<Option<Recusa>, DbError> {
    let envios = envios as i64;
    if envios > politica.teto_por_hora {
        return Ok(Some(Recusa::EnviosDemais {
            envios,
            teto: politica.teto_por_hora,
        }));
    }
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
    if na_ultima_hora + envios > politica.teto_por_hora {
        return Ok(Some(Recusa::LimitePorHora));
    }
    Ok(None)
}

/// Primeira etapa: confere origem, destinos, cota e teto, e diz o que copiar.
/// Não grava nada.
#[tracing::instrument(
    skip_all,
    fields(mensagens = pedido.mensagem_ids.len(), destinos = pedido.atendimento_ids.len())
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
    let origens = match origens_do_pedido(tx, ctx, pedido).await? {
        Ok(origens) => origens,
        Err(recusa) => return Ok(Preparacao::Recusado(recusa)),
    };

    let mut aceitos = Vec::new();
    let mut recusados = Vec::new();
    for (id, motivo) in
        avaliar_destinos(tx, ctx, &pedido.atendimento_ids, origens[0].atendimento_id).await?
    {
        match motivo {
            Some(motivo) => recusados.push(ResultadoDoDestino::recusado(id, motivo)),
            None => aceitos.push(id),
        }
    }
    if !aceitos.is_empty() {
        let por_destino = origens
            .iter()
            .filter_map(Origem::midia)
            .fold(0i64, |soma, m| soma.saturating_add(m.bytes));
        let bytes = por_destino.saturating_mul(aceitos.len() as i64);
        let envios = origens.len() * aceitos.len();
        if let Some(recusa) = conferir_limites(tx, ctx, politica, envios, bytes).await? {
            return Ok(Preparacao::Recusado(recusa));
        }
    }
    let midias: Vec<MidiaDeOrigem> = origens
        .iter()
        .filter_map(|o| {
            o.midia().map(|m| MidiaDeOrigem {
                mensagem_id: o.mensagem_id,
                chave: m.chave.clone(),
                mimetype: m.mimetype.clone(),
            })
        })
        .collect();
    let mut copias = Vec::with_capacity(aceitos.len() * midias.len());
    for &atendimento_id in &aceitos {
        for midia in &midias {
            copias.push(CopiaDeDestino {
                mensagem_id: midia.mensagem_id,
                atendimento_id,
                chave: chave_da_copia(pedido.action_id, midia.mensagem_id, atendimento_id),
            });
        }
    }
    Ok(Preparacao::Pronto {
        midias,
        copias,
        aceitos,
        recusados,
    })
}

/// Categoria e tamanho lidos do objeto pelo `data_storage`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct MidiaConferida {
    pub mensagem_id: i32,
    pub categoria: String,
    pub bytes: i64,
}

/// O que a conferência e a cópia no bucket constataram.
#[derive(Debug, Clone)]
pub struct Conferido {
    /// Uma por mídia da seleção; vazio quando só há texto.
    pub midias: Vec<MidiaConferida>,
    /// Atendimentos em que todas as cópias deram certo.
    pub atendimento_ids: Vec<i32>,
}

/// Segunda etapa: revalida sob trava por tenant e grava os aceitos juntos.
#[tracing::instrument(
    skip_all,
    fields(
        mensagens = pedido.mensagem_ids.len(),
        destinos = pedido.atendimento_ids.len(),
        copiados = conferido.atendimento_ids.len()
    )
)]
pub async fn gravar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    pedido: &Pedido,
    conferido: &Conferido,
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
    let origens = match origens_do_pedido(tx, ctx, pedido).await? {
        Ok(origens) => origens,
        Err(recusa) => return Ok(Gravacao::Recusado(recusa)),
    };
    // Cada mídia da seleção tem de ter passado pela conferência.
    let mut itens = Vec::with_capacity(origens.len());
    for origem in &origens {
        let conferida = conferido
            .midias
            .iter()
            .find(|m| m.mensagem_id == origem.mensagem_id);
        if origem.midia().is_some() != conferida.is_some() {
            return Ok(Gravacao::Recusado(Recusa::ArquivoExpirado));
        }
        itens.push((origem, conferida));
    }

    let destinos: Vec<(i32, Option<&'static str>)> =
        avaliar_destinos(tx, ctx, &pedido.atendimento_ids, origens[0].atendimento_id)
            .await?
            .into_iter()
            .map(|(id, motivo)| {
                let sem_copia = !conferido.atendimento_ids.contains(&id);
                (id, motivo.or(sem_copia.then_some(MOTIVO_COPIA)))
            })
            .collect();
    let aceitos = destinos.iter().filter(|(_, m)| m.is_none()).count();
    if aceitos > 0 {
        let por_destino = conferido
            .midias
            .iter()
            .fold(0i64, |soma, m| soma.saturating_add(m.bytes));
        let bytes = por_destino.saturating_mul(aceitos as i64);
        let envios = origens.len() * aceitos;
        if let Some(recusa) = conferir_limites(tx, ctx, politica, envios, bytes).await? {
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

    // Um atendimento de cada vez, com a seleção inteira: quem recebe vê as
    // mensagens em sequência, na ordem da conversa.
    let mut resultados = Vec::with_capacity(destinos.len());
    for (id, motivo) in destinos {
        if let Some(motivo) = motivo {
            resultados.push(ResultadoDoDestino::recusado(id, motivo));
            continue;
        }
        let mut message_ids = Vec::with_capacity(itens.len());
        for (origem, conferida) in &itens {
            let dados = DadosDoEncaminhamento {
                lote: pedido.action_id,
                mensagem_origem: origem.mensagem_id,
                selo: origem.selo,
                disponivel_em: horario,
            };
            let msg = match (&origem.conteudo, conferida) {
                (ConteudoDaOrigem::Texto(texto), _) => {
                    gravar_texto_encaminhado(tx, ctx, id, texto, dados, traceparent).await?
                }
                (ConteudoDaOrigem::Midia(midia), Some(conferida)) => {
                    // Áudio não leva legenda no WhatsApp.
                    let legenda = if conferida.categoria == "audio" {
                        ""
                    } else {
                        pedido.legenda.as_deref().unwrap_or(&midia.legenda).trim()
                    };
                    gravar_midia_de_saida(
                        tx,
                        ctx,
                        SaidaDeMidia {
                            atendimento_id: id,
                            chave: &chave_da_copia(pedido.action_id, origem.mensagem_id, id),
                            mimetype: &midia.mimetype,
                            categoria: &conferida.categoria,
                            nome_arquivo: &midia.nome_arquivo,
                            legenda,
                            is_ptt: midia.is_ptt,
                            bytes: conferida.bytes,
                            encaminhamento: Some(dados),
                        },
                        traceparent,
                    )
                    .await?
                }
                // Já recusado acima: mídia sem conferência não chega aqui.
                (ConteudoDaOrigem::Midia(_), None) => {
                    return Ok(Gravacao::Recusado(Recusa::ArquivoExpirado))
                }
            };
            message_ids.push(msg.id);
            // Nunca o mesmo horário: é ele que mantém a ordem na saída.
            horario += politica.sortear_intervalo().max(Duration::milliseconds(1));
        }
        resultados.push(ResultadoDoDestino {
            atendimento_id: id,
            aceito: true,
            message_id: message_ids.first().copied().unwrap_or_default(),
            message_ids,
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
        gravado_de: (aceitos > 0).then_some(origens[0].atendimento_id),
    })
}

/// Atendimento em aberto que pode receber mensagens encaminhadas.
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
    /// F2 (plano 47) — a empresa principal do contato; vazia sem vínculo.
    pub contato_empresa: String,
    /// F3 — o contato tem mais de um número (`contato_telefone` é o desta
    /// conversa).
    pub contato_varios_numeros: bool,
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
/// primeiro. A mensagem de origem é conferida antes, para a tela avisar logo ao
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
    let atendimento_origem = match carregar_origens(tx, ctx, &[mensagem_id]).await? {
        Ok(origens) => origens[0].atendimento_id,
        Err(recusa) => return Ok(Err(recusa)),
    };
    let busca = busca.trim();
    // `translate` no lugar de `unaccent`, que não está instalada no banco.
    let linhas = sqlx::query_as::<_, DestinoDeEncaminhamento>(concat!(
        r#"SELECT a.id AS atendimento_id,
                  COALESCE(NULLIF(TRIM(c.nome_contato), ''),
                           NULLIF(TRIM(c.nome_perfil_whatsapp), ''), '') AS contato_nome,
                  COALESCE(a.telefone_conversa, c.telefone, '') AS contato_telefone,
                  COALESCE(c.foto_perfil, '') AS contato_foto_chave,
                  a.status,
                  COALESCE(at.nome, '') AS atendente_nome,
                  COALESCE(a.data_ultima_mensagem, a.data_inicio) AS data_ultima_mensagem, "#,
        crate::empresa_do_contato!(),
        r#" AS contato_empresa,
                  (SELECT COUNT(*) > 1 FROM oraculo_contato_telefone vt
                    WHERE vt.tenant_id = c.tenant_id AND vt.contato_id = c.id
                      AND vt.excluido_em IS NULL) AS contato_varios_numeros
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
                   OR regexp_replace(COALESCE(a.telefone_conversa, c.telefone, ''), '\D', '', 'g')
                      LIKE ANY($4)
                   OR EXISTS (SELECT 1 FROM oraculo_cliente_contatos bv
                                JOIN oraculo_cliente bc
                                  ON bc.id = bv.cliente_id AND bc.tenant_id = bv.tenant_id
                               WHERE bv.tenant_id = c.tenant_id AND bv.contato_id = c.id
                                 AND bc.excluido_em IS NULL
                                 AND texto_de_busca(bc.nome_fantasia)
                                     LIKE '%' || texto_de_busca($3) || '%'))
            ORDER BY COALESCE(a.data_ultima_mensagem, a.data_inicio) DESC, a.id DESC
            LIMIT $9"#
    ))
    .bind(ctx.tenant_id)
    .bind(atendimento_origem)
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
            mensagem_ids: vec![1],
            atendimento_ids: ids,
            legenda: None,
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
    fn selecao_vai_de_uma_a_trinta_mensagens_sem_repeticao() {
        let com = |ids: Vec<i32>| Pedido {
            mensagem_ids: ids,
            ..pedido(vec![1])
        };
        assert!(com((1..=30).collect()).validar().is_ok());
        assert_eq!(com(vec![]).validar(), Err(Recusa::SemMensagem));
        assert_eq!(
            com((1..=31).collect()).validar(),
            Err(Recusa::MensagensDemais)
        );
        assert_eq!(com(vec![4, 4]).validar(), Err(Recusa::MensagemRepetida));
        // Legenda nova só para uma mídia de cada vez.
        let com_legenda = Pedido {
            legenda: Some("oi".into()),
            ..com(vec![1, 2])
        };
        assert_eq!(com_legenda.validar(), Err(Recusa::MensagensDemais));
    }

    #[test]
    fn texto_e_reconhecido_e_a_legenda_nunca_e_o_nome_do_arquivo() {
        for tipo in ["texto", "conversation", "extendedTextMessage"] {
            assert!(e_texto(tipo), "{tipo}");
        }
        for tipo in ["contato", "localizacao", "enquete", "reacao", "imagem"] {
            assert!(!e_texto(tipo), "{tipo}");
        }
        assert_eq!(legenda_original(" segue ", "a.pdf"), "segue");
        assert_eq!(legenda_original("a.pdf", "a.pdf"), "");
        assert_eq!(legenda_original("https://cdn/x", ""), "");
    }

    #[test]
    fn resultado_guardado_antes_do_lote_ainda_e_lido() {
        let antigo: ResultadoDoDestino = serde_json::from_value(serde_json::json!({
            "atendimento_id": 1, "aceito": true, "message_id": 7, "motivo": ""
        }))
        .expect("formato antigo");
        assert!(antigo.message_ids.is_empty());
        assert_eq!(antigo.message_id, 7);
    }

    #[test]
    fn legenda_conta_caracteres_e_nao_bytes() {
        let com = |n: usize| Pedido {
            legenda: Some("ã".repeat(n)),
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
    fn chave_da_copia_e_estavel_e_muda_por_mensagem_destino_e_lote() {
        let lote = Uuid::from_u128(7);
        let chave = chave_da_copia(lote, 1, 12);
        assert_eq!(chave, chave_da_copia(lote, 1, 12));
        assert_ne!(chave, chave_da_copia(lote, 1, 13));
        assert_ne!(chave, chave_da_copia(lote, 2, 12));
        assert_ne!(chave, chave_da_copia(Uuid::from_u128(8), 1, 12));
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
