//! N4.2 — contadores de uso por tenant (mensagens, mídia), expostos via
//! OpenTelemetry (Prometheus, via otel-collector). Cada instrumento é criado uma
//! única vez (`OnceLock`) e reutilizado — evita recriar o contador a cada chamada.
//! Contadores são agregados (sem PII/telefone/conteúdo) — só `tenant_id` como rótulo.

use opentelemetry::{global, metrics::Counter, KeyValue};
use std::sync::OnceLock;

fn contador_mensagens() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_mensagens_total")
            .with_description("Total de mensagens WhatsApp processadas, por tenant e direção")
            .init()
    })
}

fn contador_midia() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_midia_arquivos_total")
            .with_description("Total de arquivos de mídia armazenados, por tenant")
            .init()
    })
}

/// N8.5/E1 — contador de eventos descartados na ingestão, por motivo. Existe para
/// que o descarte seja *visível* sem depender de log: o filtro de grupo acerta
/// silenciosamente, e sem métrica não há como distinguir "não chegou mensagem de
/// grupo" de "o filtro comeu mensagem boa".
fn contador_eventos_descartados() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_webhook_evento_descartado_total")
            .with_description("Eventos de webhook descartados na ingestão, por tenant e motivo")
            .init()
    })
}

/// P4 (correcoes-app-windows-flutter) — contador das decisões de transferência
/// da IA que chegaram ao worker, por desfecho e motor. Torna visível, sem
/// depender de log, a transferência que a IA decidiu e não aconteceu.
fn contador_transferencia_ia() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_transferencia_ia_total")
            .with_description("Transferências decididas pela IA, por resultado e motor")
            .init()
    })
}

/// Respostas da IA geradas sem consultar a base, por falha do embedding.
fn contador_resposta_sem_base() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_ia_sem_base_total")
            .with_description("Respostas da IA sem a base de conhecimento por falha do embedding")
            .init()
    })
}

/// Conta uma resposta que saiu sem a base de conhecimento.
pub fn registrar_resposta_sem_base() {
    contador_resposta_sem_base().add(1, &[]);
}

/// Direção da mensagem para o contador de uso (rótulo de baixa cardinalidade).
#[derive(Clone, Copy)]
pub enum DirecaoMensagem {
    Recebida,
    Enviada,
}

impl DirecaoMensagem {
    fn as_str(&self) -> &'static str {
        match self {
            DirecaoMensagem::Recebida => "recebida",
            DirecaoMensagem::Enviada => "enviada",
        }
    }
}

/// Incrementa o contador de mensagens processadas para o tenant no caminho de
/// ingestão (`webhook_ingress`) ou envio (`data_whatsapp`).
pub fn registrar_mensagem(tenant_id: &str, direcao: DirecaoMensagem) {
    contador_mensagens().add(
        1,
        &[
            KeyValue::new("tenant_id", tenant_id.to_string()),
            KeyValue::new("direcao", direcao.as_str()),
        ],
    );
}

/// Incrementa o contador de arquivos de mídia armazenados para o tenant.
pub fn registrar_midia_armazenada(tenant_id: &str) {
    contador_midia().add(1, &[KeyValue::new("tenant_id", tenant_id.to_string())]);
}

/// Incrementa o contador de eventos descartados na ingestão.
///
/// `motivo` precisa ser um literal de baixa cardinalidade (`"grupo"`,
/// `"remetente_ignorado"`, …) — nunca telefone, JID ou conteúdo.
pub fn registrar_evento_descartado(tenant_id: &str, motivo: &'static str) {
    contador_eventos_descartados().add(
        1,
        &[
            KeyValue::new("tenant_id", tenant_id.to_string()),
            KeyValue::new("motivo", motivo),
        ],
    );
}

/// P1.1-B — Contador de eventos realtime publicados, por tipo e resultado (dedupe).
fn contador_realtime_publicado() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_realtime")
            .u64_counter("smartcore_realtime_publicado_total")
            .with_description("Total de eventos realtime publicados no bus, por tipo e resultado (publicado/duplicado)")
            .init()
    })
}

/// Registra publicação de evento realtime com dedupe: `resultado` é `"publicado"`,
/// `"duplicado"` ou `"redis_fora"`.
pub fn registrar_realtime_publicado(evento_tipo: &str, resultado: &'static str) {
    contador_realtime_publicado().add(
        1,
        &[
            KeyValue::new("evento", evento_tipo.to_string()),
            KeyValue::new("resultado", resultado),
        ],
    );
}

/// P1.1-B — contador das drenagens da janela de agregação do bot
/// (`buffer_mensagens`), por motivo do flush.
fn contador_buffer_flush() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_buffer_flush_total")
            .with_description("Drenagens da janela de agregação de mensagens do bot, por motivo")
            .init()
    })
}

/// Incrementa o contador de drenagens do buffer de agregação.
///
/// `motivo` é literal de baixa cardinalidade (`"timer"`: a janela venceu com
/// mensagens; `"vazio"`: nada a drenar ou Redis indisponível). O `tenant_id`
/// fica de fora de propósito: o recorte por tenant está no span `buffer.janela`.
pub fn registrar_buffer_flush(motivo: &'static str) {
    contador_buffer_flush().add(1, &[KeyValue::new("motivo", motivo)]);
}

/// P6 (correcoes-app-windows-flutter) — contador das sincronizações da foto do
/// contato no R2, por desfecho.
fn contador_contato_foto() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_contato_foto_total")
            .with_description("Sincronizações da foto do contato, por resultado")
            .init()
    })
}

/// Incrementa o contador de sincronizações da foto do contato.
///
/// `resultado` é literal de baixa cardinalidade (`"ok"`, `"sem_foto"`,
/// `"host_recusado"`, `"grande_demais"`, `"erro"`). O `tenant_id` fica de fora
/// de propósito: o recorte por tenant está no span `contato.foto.sincronizar`.
pub fn registrar_contato_foto(resultado: &'static str) {
    contador_contato_foto().add(1, &[KeyValue::new("resultado", resultado)]);
}

/// F3c (plano 47) — conversas em que o provedor só mandou o LID e o telefone
/// não é conhecido. Conta a marca nova, não cada mensagem.
fn contador_contato_so_lid() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_contato_so_lid_total")
            .with_description("Contatos criados só com o identificador do WhatsApp")
            .init()
    })
}

/// Soma ao contador de contatos sem telefone conhecido (só LID).
///
/// `0` na subida do serviço cria a série: sem ela, o primeiro caso não aparece
/// no `increase()` do alerta.
pub fn registrar_contato_so_lid(quantidade: u64) {
    contador_contato_so_lid().add(quantidade, &[]);
}

/// F5 (plano 47) — junções de contatos e as desfeitas, por resultado.
fn contador_contato_uniao() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_contato_uniao_total")
            .with_description("Junções de contatos, por ação e resultado")
            .init()
    })
}

/// Conta uma junção (`"juntar"`) ou a volta dela (`"desfazer"`), com o
/// resultado `"ok"`, `"recusado"` ou `"erro"`.
pub fn registrar_contato_uniao(acao: &'static str, resultado: &'static str) {
    contador_contato_uniao().add(
        1,
        &[
            KeyValue::new("acao", acao),
            KeyValue::new("resultado", resultado),
        ],
    );
}

/// Mensagens do histórico do aparelho (`HistorySync`), por desfecho.
fn contador_historico_whatsapp() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_historico_whatsapp_mensagens_total")
            .with_description("Mensagens do histórico do WhatsApp, por desfecho")
            .init()
    })
}

/// Soma `quantidade` mensagens do histórico do WhatsApp num desfecho.
///
/// `desfecho` é literal de baixa cardinalidade: `"recebida"`,
/// `"fora_de_conversa_individual"`, `"sem_texto"`, `"acima_do_limite"`,
/// `"repetida_no_lote"` (ingestão) e `"gravada"`, `"duplicada"`,
/// `"sem_contato"`, `"sem_atendimento"`, `"ignorada"`, `"erro"` (worker).
/// Quantidade zero não é registrada.
pub fn registrar_historico_whatsapp(desfecho: &'static str, quantidade: u64) {
    if quantidade > 0 {
        contador_historico_whatsapp().add(quantidade, &[KeyValue::new("desfecho", desfecho)]);
    }
}

/// Incrementa o contador de transferências decididas pela IA.
///
/// `resultado` e `motor` precisam ser literais de baixa cardinalidade
/// (`"aplicada"`, `"fluxo_desconhecido"`, …; `"llm"`, `"jev"`). O `tenant_id`
/// fica de fora de propósito: o recorte por tenant está no span
/// `ia.transferencia`, não no rótulo da métrica.
pub fn registrar_transferencia_ia(resultado: &'static str, motor: &'static str) {
    contador_transferencia_ia().add(
        1,
        &[
            KeyValue::new("resultado", resultado),
            KeyValue::new("motor", motor),
        ],
    );
}

/// D1/B2 (plano 44) — contatos criados ou renomeados por importação (arquivo
/// ou agenda do WhatsApp). Sem tenant nem PII: só origem e resultado.
fn contador_contatos_importados() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_contatos_importados_total")
            .with_description(
                "Contatos criados ou renomeados por importação, por origem e resultado",
            )
            .init()
    })
}

/// `origem` = `arquivo` | `agenda_whatsapp`; `resultado` = `criado` |
/// `renomeado` | `numero_acrescentado`. Quantidade zero não registra nada.
pub fn registrar_contatos_importados(
    origem: &'static str,
    resultado: &'static str,
    quantidade: u64,
) {
    if quantidade == 0 {
        return;
    }
    contador_contatos_importados().add(
        quantidade,
        &[
            KeyValue::new("origem", origem),
            KeyValue::new("resultado", resultado),
        ],
    );
}

/// C1 (plano 44) — consultas de CNPJ por fonte e resultado. Sem tenant nem
/// CNPJ: o recorte por tenant está no span `ConsultarCnpj`.
fn contador_cnpj_consultas() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_cnpj_consultas_total")
            .with_description("Consultas de CNPJ em fonte pública, por fonte e resultado")
            .init()
    })
}

/// `fonte` = `brasilapi` | `minhareceita` | `cnpja` | `cache` | `todas`;
/// `resultado` = `encontrado` | `nao_encontrado` | `indisponivel` |
/// `invalida` | `limite`. A taxa de `todas`/`indisponivel` é o sinal de que
/// as fontes gratuitas pararam de responder.
pub fn registrar_consulta_cnpj(fonte: &'static str, resultado: &'static str) {
    contador_cnpj_consultas().add(
        1,
        &[
            KeyValue::new("fonte", fonte),
            KeyValue::new("resultado", resultado),
        ],
    );
}

/// Desfecho da análise de uma mídia pela IA. Sem tenant no rótulo: qual empresa
/// foi está na auditoria (`midia.analise_falhou`).
///
/// `tipo` = `audio` | `image` | `video`; `resultado` = `analisada` | `falhou` |
/// `sem_fala` (o áudio foi lido e não tem fala: não é falha do serviço) |
/// `desligada` (o motor está com a transcrição desligada).
pub fn registrar_midia_analise(tipo: &'static str, resultado: &'static str) {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_midia_analise_total")
            .with_description("Análises de mídia pela IA, por tipo e resultado")
            .init()
    })
    .add(
        1,
        &[
            KeyValue::new("tipo", tipo),
            KeyValue::new("resultado", resultado),
        ],
    );
}

/// Sugestão de escrita (plano 46). Sem tenant no rótulo: o recorte por empresa
/// está no span `SugerirEscrita`.
fn contador_sugestao_escrita() -> &'static Counter<u64> {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_sugestao_escrita_total")
            .with_description("Pedidos de sugestão de escrita, por situação")
            .init()
    })
}

/// `situacao` = `sugerida` | `sem_mudanca` | `descartada` | `desligada` |
/// `limite` | `indisponivel` | `tamanho_invalido`.
pub fn registrar_sugestao_escrita(situacao: &'static str) {
    contador_sugestao_escrita().add(1, &[KeyValue::new("situacao", situacao)]);
}

/// Empresas que chegaram a 80% do teto diário de sugestões. O log do mesmo
/// instante diz qual. Zero na subida cria a série: sem isso, o primeiro aviso
/// não contaria como aumento.
pub fn registrar_sugestao_teto_proximo(quantidade: u64) {
    static C: OnceLock<Counter<u64>> = OnceLock::new();
    C.get_or_init(|| {
        global::meter("smartcore_usage")
            .u64_counter("smartcore_sugestao_escrita_teto_proximo_total")
            .with_description("Empresas que chegaram a 80% do teto diário de sugestões")
            .init()
    })
    .add(quantidade, &[]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrar_contatos_importados_nao_entra_em_panico() {
        registrar_contatos_importados("arquivo", "criado", 3);
        registrar_contatos_importados("agenda_whatsapp", "renomeado", 0);
    }

    #[test]
    fn direcao_mensagem_as_str_cobre_ambas_variantes() {
        assert_eq!(DirecaoMensagem::Recebida.as_str(), "recebida");
        assert_eq!(DirecaoMensagem::Enviada.as_str(), "enviada");
    }

    #[test]
    fn direcao_mensagem_e_copy() {
        // `DirecaoMensagem` é Copy: usar após passar por valor não move.
        let d = DirecaoMensagem::Recebida;
        let _copia = d;
        assert_eq!(d.as_str(), "recebida");
    }

    #[test]
    fn registrar_mensagem_nao_entra_em_panico() {
        // Sem MeterProvider instalado, o instrumento global é no-op; o teste garante
        // que o caminho de rótulos (tenant_id + direção) executa sem panic para ambas
        // as direções e que o contador é criado uma única vez (OnceLock).
        registrar_mensagem("tenant-a", DirecaoMensagem::Recebida);
        registrar_mensagem("tenant-a", DirecaoMensagem::Enviada);
        registrar_mensagem("tenant-b", DirecaoMensagem::Recebida);
    }

    #[test]
    fn registrar_midia_armazenada_nao_entra_em_panico() {
        registrar_midia_armazenada("tenant-a");
        registrar_midia_armazenada("tenant-b");
    }

    #[test]
    fn registrar_evento_descartado_nao_entra_em_panico() {
        registrar_evento_descartado("tenant-a", "grupo");
        registrar_evento_descartado("tenant-a", "remetente_ignorado");
        registrar_evento_descartado("tenant-b", "grupo");
    }

    #[test]
    fn registrar_transferencia_ia_nao_entra_em_panico() {
        registrar_transferencia_ia("aplicada", "jev");
        registrar_transferencia_ia("fluxo_desconhecido", "llm");
    }

    #[test]
    fn registrar_historico_whatsapp_nao_entra_em_panico() {
        registrar_historico_whatsapp("recebida", 10);
        registrar_historico_whatsapp("gravada", 0);
    }

    #[test]
    fn registrar_sugestao_escrita_nao_entra_em_panico() {
        registrar_sugestao_escrita("sugerida");
        registrar_sugestao_teto_proximo(0);
    }

    #[test]
    fn registrar_contato_foto_nao_entra_em_panico() {
        registrar_contato_foto("ok");
        registrar_contato_foto("sem_foto");
        registrar_contato_foto("erro");
    }
}
