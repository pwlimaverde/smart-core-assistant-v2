//! Port (abstração) do domínio Atendimento do data_postgres.
//! O handler depende SOMENTE desta trait; a transação (incl. o padrão outbox da
//! persistência de mensagem) vive no adapter (DIP).

use async_trait::async_trait;
use infrastructure_postgres::atendimentos::atendimentos::{Atendimento, ConversaDaMensagem};
use infrastructure_postgres::atendimentos::encaminhamento::{
    Conferido, DestinoDeEncaminhamento, Gravacao, Pedido, Preparacao, Recusa,
};
use infrastructure_postgres::atendimentos::mensagens::{
    AnexoMidia, DestinoEnvioOutbound, Mensagem,
};
use infrastructure_postgres::atendimentos::reanalise_midia::{MidiaSemAnalise, ResultadoReanalise};
use infrastructure_postgres::operacional::fluxos::FluxoDisponivel;
use infrastructure_postgres::{DbError, RequestContext};
use uuid::Uuid;

/// Campo já coletado de um atendimento (N6.3, input-only para o Responder).
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CampoColetadoDto {
    pub slug: String,
    pub nome: String,
    pub valor: String,
}

/// Campo obrigatório ainda não coletado de um atendimento (N6.3, input-only).
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CampoPendenteDto {
    pub slug: String,
    pub nome: String,
    pub descricao: String,
    pub hint: String,
}

/// Um campo que a IA diz ter extraído da mensagem do cliente (C1).
///
/// `valor_json` chega como o LLM devolveu: é texto até o servidor conferir
/// contra o `tipo` do catálogo. Confiar na forma aqui seria confiar no LLM
/// para definir o esquema.
#[derive(Clone, Default, serde::Deserialize)]
pub struct CampoExtraidoDto {
    pub slug: String,
    pub valor_json: String,
    pub confianca: f64,
    /// Trecho da mensagem do cliente que originou o valor. Sem ele, ou com ele
    /// fora da mensagem, o valor não é gravado (V3). `default` mantém
    /// compatível um `ia_engine` que ainda não envia o campo.
    #[serde(default)]
    pub frase_origem: String,
}

/// `Debug` manual: `valor_json` e `frase_origem` são fala do cliente e podem
/// trazer CPF, endereço ou telefone (V5). Só o slug e a confiança aparecem.
impl std::fmt::Debug for CampoExtraidoDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CampoExtraidoDto")
            .field("slug", &self.slug)
            .field("confianca", &self.confianca)
            .finish_non_exhaustive()
    }
}

/// O que aconteceu com cada campo que a IA mandou.
///
/// Os descartes vêm separados por motivo de propósito: é a diferença entre
/// "a IA não preenche" e "a IA preenche errado", e sem ela não há como
/// calibrar o piso de confiança.
#[derive(Clone, Default, serde::Serialize)]
pub struct ResumoCamposExtraidos {
    pub recebidos: usize,
    pub gravados: usize,
    pub slug_desconhecido: usize,
    pub extracao_desligada: usize,
    pub tipo_invalido: usize,
    pub abaixo_do_piso: usize,
    /// Valor sem frase do cliente, ou com frase que não está na mensagem de
    /// origem. Era o caso de a IA ter inventado ou deduzido o dado.
    pub sem_frase_de_origem: usize,
    /// Humano escreveu ou apagou ali. Não é erro da IA: é a guarda operando.
    pub humano_no_caminho: usize,
    /// Clientes já cadastrados com o CPF/CNPJ que a IA gravou nesta rodada,
    /// e a que o contato do atendimento ainda não está ligado. Alimenta a
    /// trilha da sugestão de vínculo (`contato.vinculo_sugerido_ia`). Só ids:
    /// o documento não sai do adaptador. Documento regravado igual não entra,
    /// para a sugestão não se repetir a cada rajada.
    #[serde(skip)]
    pub clientes_sugeridos: Vec<i32>,
}

/// `Debug` manual, só com contagens: o resumo vai para log e panic (V5).
impl std::fmt::Debug for ResumoCamposExtraidos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResumoCamposExtraidos")
            .field("recebidos", &self.recebidos)
            .field("gravados", &self.gravados)
            .field("slug_desconhecido", &self.slug_desconhecido)
            .field("extracao_desligada", &self.extracao_desligada)
            .field("tipo_invalido", &self.tipo_invalido)
            .field("abaixo_do_piso", &self.abaixo_do_piso)
            .field("sem_frase_de_origem", &self.sem_frase_de_origem)
            .field("humano_no_caminho", &self.humano_no_caminho)
            .field("clientes_sugeridos", &self.clientes_sugeridos.len())
            .finish()
    }
}

/// Campos personalizados resolvidos de um atendimento: já coletados (com valor)
/// e obrigatórios ainda pendentes (N6.3, input-only para o Responder).
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CamposAtendimentoDto {
    pub coletados: Vec<CampoColetadoDto>,
    pub pendentes: Vec<CampoPendenteDto>,
}

/// Resultado de uma transferência de atendimento para outro fluxo decidida pela IA (N6.3).
#[derive(Debug, Clone, Default)]
pub struct TransferenciaFluxoOutcome {
    /// `true` quando a transferência efetivamente ocorreu.
    pub transferido: bool,
    pub fluxo_id: Option<i32>,
    pub fluxo_nome: Option<String>,
    pub etapa_id: Option<i32>,
    pub etapa_nome: Option<String>,
    /// Motivo quando `transferido == false` (ex.: "fluxo_inexistente", "sem_etapa_inicial").
    pub reason: Option<String>,
    /// D2 — quem recebeu a conversa no rodízio, quando houve alguém para receber.
    ///
    /// `None` não é erro: fluxo sem atendente disponível deixa o cartão na fila
    /// do destino, que é melhor que recusar a transferência e devolver o cliente
    /// a uma IA que já declarou não dar conta.
    pub atendente_id: Option<i32>,
    pub atendente_nome: Option<String>,
    /// B5 (D6) — usuário do sistema de quem recebeu, para o aviso chegar à
    /// sessão certa. `None` quando o atendente não tem login.
    pub atendente_usuario_id: Option<i32>,
}

/// Resultado da aplicação da política de ticket/Kanban sobre um atendimento (WS-2.4).
#[derive(Debug, Clone, Default)]
pub struct TicketKanbanOutcome {
    /// `true` quando o atendimento foi efetivamente posicionado/movido no Kanban.
    pub moved: bool,
    /// Status do ticket após a política (ex.: "fila").
    pub status: String,
    /// Etapa de destino, quando houve movimento.
    pub etapa_id: Option<i32>,
    /// Nome da etapa de destino (para auditoria/realtime).
    pub etapa_nome: Option<String>,
    /// Fluxo resolvido para o atendimento.
    pub fluxo_id: Option<i32>,
    /// Motivo quando `moved == false` (ex.: "ja_posicionado", "sem_fluxo", "sem_etapa_inicial").
    pub reason: Option<String>,
}

/// Metadados de origem de uma mensagem que chega para ser persistida — o que o
/// provedor de WhatsApp informou sobre ela. Todos opcionais: o caminho do bot e o
/// do painel não têm nenhum deles.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OrigemMensagem {
    /// stanzaId da própria mensagem. Presente, é a chave natural de idempotência:
    /// reentrega do mesmo evento pelo bus devolve a mensagem já persistida em vez
    /// de duplicá-la no chat.
    pub message_id_whatsapp: Option<String>,
    /// stanzaId da mensagem citada (reply do WhatsApp), a resolver para o id interno.
    pub citando_message_id_whatsapp: Option<String>,
    /// `true` quando a mensagem já trafegou pelo WhatsApp antes de chegar aqui
    /// (mensagem `fromMe`, digitada pelo atendente no próprio celular): nasce
    /// `status_envio='sent'` para o worker não reenviá-la ao contato.
    pub ja_entregue: bool,
    /// Confiança (0..1) da IA na resposta que esta linha carrega.
    ///
    /// Só faz sentido para mensagens do **bot**. Fica na linha da resposta, e
    /// não na pergunta como na v1, porque a v2 responde a uma **rajada
    /// agregada** — não existe "a mensagem respondida", existe o conjunto.
    ///
    /// Antes disto o campo `confianca_resposta` era sempre nulo em produção: o
    /// worker descartava o valor que o `ia_engine` devolvia, e o único `UPDATE`
    /// que o gravava era chamado apenas por um teste. Sem histórico não há como
    /// calibrar limiar nenhum — daí gravar vir antes de decidir.
    pub confianca_resposta: Option<f64>,
    /// P8 — o que não cabe em `conteudo`: opções da enquete, itens da lista,
    /// rótulos dos botões, vCard do contato. A coluna `metadados` existe desde a
    /// 0006 e a ingestão nunca escreveu nela.
    pub metadados: Option<serde_json::Value>,
    /// Horário original da mensagem no WhatsApp (`messageTimestamp`). Ausente =
    /// horário da gravação. Sem ele, a reentrega tardia de uma mensagem antiga
    /// entrava na conversa com o horário de chegada, fora de ordem.
    pub timestamp: Option<chrono::DateTime<chrono::Utc>>,
}

/// O que a importação do histórico fez com uma conversa (só contagens).
pub use infrastructure_postgres::atendimentos::mensagens::ResumoImportacaoHistorico;

/// N9/E1 — dados de uma mídia que o atendente enviou pelo painel.
///
/// Struct, e não lista de parâmetros: são sete campos, quase todos `String`, e
/// posicionalmente seria fácil trocar `mimetype` com `nome_arquivo` sem o
/// compilador reclamar.
#[derive(Debug, Clone)]
pub struct MidiaEnviada {
    pub atendimento_id: i32,
    /// Chave do objeto no bucket (devolvida por `autorizar_upload_midia`).
    pub chave: String,
    pub mimetype: String,
    /// Nome original do arquivo. Pode conter PII (nome de cliente, nº de
    /// contrato) — não entra em log nem em auditoria.
    pub nome_arquivo: String,
    pub legenda: String,
    /// Áudio gravado na hora (push-to-talk), que o WhatsApp mostra diferente.
    pub is_ptt: bool,
    /// Tamanho conferido no bucket — não o que o cliente declarou.
    pub bytes: i64,
    /// Categoria confirmada pela inspeção de conteúdo (`image`/`audio`/…).
    pub categoria: String,
}

/// Operações de persistência do domínio Atendimento expostas aos handlers RPC.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait AtendimentoStore: Send + Sync {
    /// Lista as mensagens (thread) de um atendimento (tenant-scoped via RLS).
    ///
    /// Sem `before_id`, devolve as `limit` mais RECENTES (pulando `offset` do
    /// fim) em ordem crescente; com `before_id`, as `limit` imediatamente
    /// anteriores a ele, também crescentes.
    async fn listar_mensagens(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        limit: i64,
        offset: i64,
        // P2 — cursor da rolagem para trás. `Some(id)` ignora o `offset`.
        before_id: Option<i32>,
    ) -> Result<Vec<Mensagem>, DbError>;

    /// P4 — dono da conversa. `atendente_id = None` devolve para a fila.
    ///
    /// Devolve `false` quando a conversa já tem outro dono: atribuir não rouba
    /// conversa de quem está no meio de um atendimento.
    async fn atribuir_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        atendente_id: Option<i32>,
    ) -> Result<bool, DbError>;

    /// P5 — a linha do tempo do atendimento.
    async fn listar_timeline(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<Vec<infrastructure_postgres::atendimentos::atendimentos::EventoDaTimeline>, DbError>;

    /// P5 — as outras conversas do mesmo contato.
    async fn listar_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        limit: i64,
    ) -> Result<Vec<Atendimento>, DbError>;

    /// P5 — apaga uma nota interna.
    async fn remover_nota(
        &self,
        ctx: &RequestContext,
        nota_id: i64,
        atendimento_id: i32,
    ) -> Result<bool, DbError>;

    /// P5 — renomeia/recolore uma etiqueta do catálogo.
    async fn atualizar_etiqueta(
        &self,
        ctx: &RequestContext,
        id: i64,
        nome: &str,
        cor: &str,
        descricao: &str,
    ) -> Result<Option<infrastructure_postgres::atendimentos::etiquetas::EtiquetaAtualizada>, DbError>;

    /// P5 — tira a etiqueta do catálogo sem apagá-la das conversas.
    async fn desativar_etiqueta(&self, ctx: &RequestContext, id: i64) -> Result<bool, DbError>;

    /// P4 — o quadro em linhas, para exportação (leva nome e telefone).
    async fn exportar_quadro(
        &self,
        ctx: &RequestContext,
        departamento_id: Option<i32>,
        filtro: infrastructure_postgres::atendimentos::atendimentos::FiltroDoQuadro,
        limit: i64,
    ) -> Result<Vec<infrastructure_postgres::atendimentos::atendimentos::LinhaDoQuadro>, DbError>;

    /// P4 — urgência do cartão.
    async fn definir_prioridade(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        prioridade: &str,
    ) -> Result<bool, DbError>;

    /// P4 — o atendente ligado ao usuário logado ("atribuir a mim").
    async fn atendente_do_usuario(&self, ctx: &RequestContext) -> Result<Option<i32>, DbError>;

    /// P3 — o atendimento ativo de um telefone (sem criar nada).
    async fn buscar_atendimento_ativo_por_telefone(
        &self,
        ctx: &RequestContext,
        telefone: &str,
    ) -> Result<Option<i32>, DbError>;

    /// P3 — instância e telefone para onde mandar a presença do atendente.
    async fn resolver_destino_do_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<Option<(i64, String)>, DbError>;

    /// Lista atendimentos por status (snapshot), opcionalmente filtrando departamento.
    async fn listar_atendimentos(
        &self,
        ctx: &RequestContext,
        status: &str,
        departamento_id: Option<i32>,
        filtro: infrastructure_postgres::atendimentos::atendimentos::FiltroDoQuadro,
        limit: i64,
    ) -> Result<Vec<Atendimento>, DbError>;

    /// Persiste uma mensagem e o evento de domínio na MESMA transação ACID
    /// (padrão Outbox): grava em `atendimentos_mensagem` e em `outbox`.
    ///
    /// `action_id` (N7.2, opcional): quando presente (envio outbound do
    /// atendente via sync offline), dedupe atômico na MESMA transação —
    /// reenviar a mesma ação devolve a mensagem já persistida, sem duplicar.
    /// `None` (caminho de ingestão inbound/bot) preserva o comportamento atual.
    ///
    /// `origem`: metadados do provedor (stanzaId, citação, já entregue). Com
    /// `message_id_whatsapp` presente, a idempotência vale também para a
    /// reentrega do evento pelo bus, sem depender de `action_id`.
    #[allow(clippy::too_many_arguments)]
    async fn persistir_mensagem(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        tipo: &str,
        conteudo: &str,
        remetente: &str,
        traceparent: &str,
        action_id: Option<Uuid>,
        origem: OrigemMensagem,
    ) -> Result<Mensagem, DbError>;

    /// P9 — as mensagens do atendente que ficaram sem destino.
    async fn listar_nao_entregues(
        &self,
        ctx: &RequestContext,
    ) -> Result<Vec<infrastructure_postgres::atendimentos::mensagens::MensagemNaoEntregue>, DbError>;

    /// P8 — grava (ou apaga) a reação de alguém numa mensagem.
    ///
    /// Reação não é bolha nova: é atributo da mensagem reagida, como no WhatsApp
    /// Web. `emoji` vazio remove. `false` no retorno = mensagem alvo
    /// desconhecida — reagir a uma conversa anterior à integração é comum e não
    /// é erro.
    async fn aplicar_reacao(
        &self,
        ctx: &RequestContext,
        message_id_whatsapp: &str,
        emoji: &str,
        de: &str,
    ) -> Result<bool, DbError>;

    /// P8 — nome de perfil vindo do evento `CONTACTS` do provedor.
    ///
    /// Só atualiza quem já existe: o evento pode trazer a agenda inteira do
    /// aparelho, e criar contato a partir dele encheria a base de gente que
    /// nunca escreveu para o tenant. P6 — devolve o `contato_id` (para o
    /// worker pedir a sincronização da foto); `None` = telefone desconhecido.
    async fn atualizar_perfil_do_contato(
        &self,
        ctx: &RequestContext,
        telefone: &str,
        nome_perfil: &str,
    ) -> Result<Option<i32>, DbError>;

    /// D3 — liga/desliga a resposta automática da IA nesta conversa.
    ///
    /// `false` no retorno = atendimento inexistente ou de outro tenant.
    async fn definir_bot_da_conversa(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        habilitado: bool,
    ) -> Result<bool, DbError>;

    /// P16 — liga/desliga a marca "revisar" do cartão.
    async fn definir_revisao_pendente(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        pendente: bool,
    ) -> Result<bool, DbError>;

    /// P15 — completa o cadastro do contato com as entidades (N10 E4), só no
    /// que está vazio. Devolve `(contato_id, nomes dos campos preenchidos)`.
    async fn enriquecer_contato(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        valores: infrastructure_postgres::clientes::contatos::ValoresDoContato,
    ) -> Result<(i32, Vec<String>), DbError>;

    /// P14 — aplica as etiquetas das intenções confiantes (N10 E3).
    ///
    /// Só etiqueta que já existe e está ativa; nunca a que uma pessoa removeu
    /// neste atendimento. Devolve só as que entraram agora.
    async fn aplicar_etiquetas_da_analise(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        intencoes: Vec<(String, f64)>,
        piso: f64,
    ) -> Result<
        Vec<infrastructure_postgres::atendimentos::etiquetas::EtiquetaAplicadaPelaIa>,
        DbError,
    >;

    /// P13 — nome, telefone e foto do contato de cada cartão do quadro.
    async fn contatos_do_quadro(
        &self,
        ctx: &RequestContext,
        ids: Vec<i32>,
    ) -> Result<
        std::collections::HashMap<
            i32,
            infrastructure_postgres::atendimentos::atendimentos::ContatoDoQuadro,
        >,
        DbError,
    >;

    /// P13 — o contato de um atendimento, com a data da última consulta da foto.
    async fn contato_do_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<Option<infrastructure_postgres::atendimentos::atendimentos::ContatoComFoto>, DbError>;

    /// P6 — grava o resultado da sincronização da foto (chave do R2). `true`
    /// = a chave mudou.
    async fn registrar_foto_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        foto: infrastructure_postgres::atendimentos::atendimentos::FotoDoContato,
    ) -> Result<bool, DbError>;

    /// P6 — conexão e telefone para buscar a foto do contato.
    async fn destino_da_foto_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<Option<(i64, String)>, DbError>;

    /// B6 (N9 E4) — mensagens do contato ainda não lidas, por atendimento.
    async fn contar_nao_lidas(
        &self,
        ctx: &RequestContext,
        ids: Vec<i32>,
    ) -> Result<std::collections::HashMap<i32, i64>, DbError>;

    /// B6 — marca como lidas as mensagens do contato numa conversa e devolve o
    /// que espelhar no WhatsApp.
    async fn marcar_atendimento_lido(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<infrastructure_postgres::atendimentos::mensagens::LeituraMarcada, DbError>;

    /// O atendimento existe neste tenant e quem pede enxerga o fluxo dele?
    ///
    /// `NotFound` cobre também "é de outro tenant"; sem o fluxo, devolve
    /// `PermissionDenied`.
    async fn exigir_acesso_ao_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError>;

    /// N9/E1 — autoriza um upload de mídia e devolve a **chave** do objeto.
    ///
    /// Responde às perguntas que só o banco sabe: o atendimento é deste tenant?
    /// quem pede tem permissão no fluxo dele? a quota de armazenamento comporta
    /// mais `bytes`? Não toca no bucket — quem assina a URL é o `data_storage`.
    ///
    /// A chave é gerada aqui (e não pelo cliente) porque ela é o identificador
    /// do objeto: deixar o cliente escolhê-la permitiria sobrescrever a mídia de
    /// outra conversa do mesmo tenant.
    async fn autorizar_upload_midia(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        bytes: i64,
    ) -> Result<String, DbError>;

    /// N9/E1 — põe a mídia já conferida na conversa.
    ///
    /// Persiste a mensagem com o ponteiro do objeto, contabiliza o uso de
    /// armazenamento do tenant e publica no outbox para o worker enviar ao
    /// contato. Tudo na mesma transação: uma mensagem que aparecesse no thread
    /// sem evento no outbox ficaria eternamente "enviando" na tela.
    async fn enviar_midia(
        &self,
        ctx: &RequestContext,
        midia: MidiaEnviada,
        traceparent: &str,
        action_id: Option<Uuid>,
    ) -> Result<Mensagem, DbError>;

    /// Atendimentos em aberto que podem receber a mensagem.
    async fn listar_destinos_encaminhamento(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
        busca: String,
        limit: i64,
    ) -> Result<Result<Vec<DestinoDeEncaminhamento>, Recusa>, DbError>;

    /// Encaminhamento, etapa 1: valida o pedido e diz o que copiar no bucket.
    async fn preparar_encaminhamento(
        &self,
        ctx: &RequestContext,
        pedido: Pedido,
    ) -> Result<Preparacao, DbError>;

    /// Encaminhamento, etapa 2: grava os aceitos cuja cópia deu certo, todos na
    /// mesma transação e com horários de saída espaçados.
    async fn gravar_encaminhamento(
        &self,
        ctx: &RequestContext,
        pedido: Pedido,
        conferido: Conferido,
        traceparent: &str,
    ) -> Result<Gravacao, DbError>;

    /// N9/E2 — mídias do atendimento, da mais recente para a mais antiga.
    async fn listar_midias(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Mensagem>, DbError>;

    /// C3 — inicia um atendimento a partir de um contato já cadastrado.
    ///
    /// O booleano de retorno é `ja_existia`: **a invariante de um atendimento
    /// ativo por contato vale aqui também**. Se já há conversa aberta com essa
    /// pessoa, devolve a que existe em vez de criar a segunda — a tela abre
    /// aquela. Criar um segundo cartão duplicaria a fila e faria o operador
    /// responder em dois lugares sobre o mesmo assunto.
    #[allow(clippy::too_many_arguments)]
    async fn iniciar_atendimento_manual(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        fluxo_id: i32,
        etapa_inicial_id: i32,
        departamento_id: Option<i32>,
        assunto: Option<String>,
        numero_id: Option<i32>,
    ) -> Result<(Atendimento, bool), DbError>;

    /// C3 — quantas conversas o tenant abriu hoje sem trocar mensagem.
    ///
    /// Sustenta o teto diário. Fora da transação de propósito: uma corrida
    /// deixaria passar a 51ª de 50, e ninguém está protegido de disparo em
    /// massa por uma unidade — travar a criação para fechar essa fresta
    /// custaria mais do que resolve.
    async fn contar_conversas_abertas_hoje(&self, ctx: &RequestContext) -> Result<i64, DbError>;

    /// Busca ou cria um contato pelo telefone, e busca ou cria um atendimento ativo para esse contato.
    ///
    /// `lid` igual a `telefone` = o provedor só mandou o identificador do
    /// WhatsApp (F3c do plano 47).
    async fn resolver_atendimento_para_contato(
        &self,
        ctx: &RequestContext,
        telefone: &str,
        lid: Option<String>,
        push_name: Option<String>,
    ) -> Result<ConversaDaMensagem, DbError>;

    /// Grava as mensagens de texto do histórico do aparelho (`HistorySync`) de
    /// uma conversa individual.
    ///
    /// Só para contato que JÁ existe no tenant: o histórico traz a agenda de
    /// conversas inteira do celular, e criar contato e atendimento para cada
    /// uma encheria o quadro de conversas que ninguém abriu na plataforma. Cada
    /// mensagem vai para o atendimento do contato em curso no horário dela
    /// (ou o primeiro, se for anterior a todos), nasce lida e com o horário
    /// original, e não dispara nada (sem outbox, sem bot, sem SLA). O stanzaId
    /// é a chave de idempotência: reenviar o mesmo histórico não duplica.
    async fn importar_historico_whatsapp(
        &self,
        ctx: &RequestContext,
        telefone: &str,
        mensagens: Vec<domain_whatsapp::historico::MensagemDoHistorico>,
    ) -> Result<ResumoImportacaoHistorico, DbError>;

    /// Atualiza o status de leitura/entrega de uma mensagem pelo ID do WhatsApp.
    /// Devolve `(mensagem_id, atendimento_id)` da linha atualizada (P1.1-B).
    async fn atualizar_status_mensagem(
        &self,
        ctx: &RequestContext,
        message_id_whatsapp: &str,
        status: &str,
    ) -> Result<Option<(i32, i32)>, DbError>;

    /// Aplica a política de ticket/Kanban: para um atendimento ainda não posicionado,
    /// resolve o fluxo padrão, coloca-o na etapa inicial ('fila'), registra o
    /// `MovimentoFluxo` automático e devolve o resultado para auditoria/realtime (WS-2.4).
    ///
    /// P7 — `instance_id` é a conexão por onde a conversa entrou (0 = não
    /// informado, clientes antigos). É o roteamento por número da v1: a conversa
    /// vai para o fluxo do departamento daquela conexão; sem departamento, ou
    /// sem fluxo ativo nele, cai no primeiro fluxo ativo do tenant como antes.
    async fn aplicar_politica_ticket_kanban(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        instance_id: i32,
    ) -> Result<TicketKanbanOutcome, DbError>;

    /// Move manualmente um atendimento para outra etapa do Kanban (drag-and-drop na
    /// tela operacional — WS-6.2). Registra o `MovimentoFluxo` (não automático) na
    /// MESMA transação da atualização de etapa, para auditoria/histórico. Além do
    /// escopo (`ctx.exigir_qualquer`, checado em `atualizar_etapa`/`criar`), o
    /// implementador DEVE aplicar o RBAC fino por fluxo (`flow_permissions`, WS-5a)
    /// via `ctx.exigir_fluxo(fluxo_id)` sobre o fluxo atual do atendimento — o escopo
    /// sozinho não barra um atendente sem permissão para aquele fluxo específico.
    ///
    /// `motivo` vazio (`""`) equivale a ausente (convenção do trait, evita o lifetime
    /// explícito que `Option<&str>` exigiria sob `mockall::automock`).
    ///
    /// `action_id` (N7.2, opcional): dedupe atômico na MESMA transação — reenviar
    /// a mesma ação (após retry/reconexão do sync offline) não reaplica o
    /// movimento. `None` (clientes antigos) preserva o comportamento atual.
    async fn mover_etapa_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        etapa_destino_id: i32,
        motivo: &str,
        action_id: Option<Uuid>,
    ) -> Result<(), DbError>;

    /// Define o status do atendimento e **move o cartão junto**.
    ///
    /// O par simétrico de `mover_etapa_atendimento`: lá a coluna manda no
    /// status, aqui o status manda na coluna. Sem isto, encerrar uma conversa
    /// pelo chat deixaria o cartão parado na coluna de trabalho, e o quadro
    /// passaria a mentir sobre o que está aberto.
    ///
    /// O movimento resultante é registrado como **automático**, para o
    /// histórico distinguir o que uma pessoa arrastou do que o sistema mexeu.
    async fn definir_status_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        novo_status: String,
        motivo: String,
    ) -> Result<serde_json::Value, DbError>;

    // ── detalhe do atendimento: etiquetas e notas ─────────────────────
    //
    // As tabelas existiam desde o começo e nenhum app as alcançava. São o que
    // transforma o cartão numa ficha: por que a conversa está parada, o que já
    // foi tentado, e o que ela tem em comum com outras.

    /// O painel lateral inteiro numa chamada: catálogo do tenant, etiquetas
    /// desta conversa e notas.
    ///
    /// Três consultas pequenas sobre o mesmo atendimento — três RPCs para
    /// montar um painel seriam três idas ao servidor a cada cartão aberto.
    async fn detalhe_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<serde_json::Value, DbError>;

    /// Cria uma etiqueta no catálogo do tenant.
    async fn criar_etiqueta(
        &self,
        ctx: &RequestContext,
        nome: String,
        cor: String,
    ) -> Result<serde_json::Value, DbError>;

    /// Aplica ou tira uma etiqueta desta conversa.
    async fn alternar_etiqueta(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        etiqueta_id: i64,
        aplicar: bool,
    ) -> Result<bool, DbError>;

    /// Anota algo na conversa. A nota é interna: o contato nunca a vê.
    async fn criar_nota(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        texto: String,
    ) -> Result<serde_json::Value, DbError>;

    /// Varredura CROSS-TENANT do scheduler do worker (F4.3b): atendimentos
    /// resolvidos aguardando feedback além do TTL. Exige `admin_pool` (BYPASSRLS).
    async fn listar_feedback_vencido(
        &self,
        ctx: &RequestContext,
        limite: i64,
        ttl_horas: i64,
    ) -> Result<Vec<Atendimento>, DbError>;

    /// Marca o atendimento (tenant-scoped) como tendo o feedback expirado.
    async fn marcar_feedback_expirado(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError>;

    /// N8.5/E3 — o atendimento está aguardando a resposta da pesquisa dentro da
    /// janela de `ttl_horas`? É o que separa "resposta da pesquisa" de "conversa
    /// nova" quando o contato volta a escrever depois de encerrado.
    async fn aguardando_avaliacao(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        ttl_horas: i64,
    ) -> Result<bool, DbError>;

    /// N8.5/E3 — grava nota (1..5) e comentário do contato. `false` quando o
    /// atendimento não estava aguardando avaliação (nada foi alterado).
    async fn registrar_avaliacao(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        nota: i32,
        comentario: &str,
    ) -> Result<bool, DbError>;

    /// Varredura CROSS-TENANT do scheduler do worker (F4.3b): mensagens com mídia
    /// vencida (idade além do limite). Exige `admin_pool` (BYPASSRLS).
    async fn listar_midias_expiradas(
        &self,
        ctx: &RequestContext,
        limite: i64,
        idade_max_dias: i64,
    ) -> Result<Vec<Mensagem>, DbError>;

    /// Marca a mídia da mensagem (tenant-scoped) como purga solicitada.
    async fn marcar_midia_purgada(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
    ) -> Result<(), DbError>;

    /// Reserva o próximo lote da reanálise de mídia. Varredura CROSS-TENANT:
    /// exige `admin_pool` (BYPASSRLS).
    async fn reservar_midias_sem_analise(
        &self,
        ctx: &RequestContext,
        limite: i64,
        tipos: Vec<String>,
        idade_max_dias: i32,
    ) -> Result<Vec<MidiaSemAnalise>, DbError>;

    /// Registra o desfecho de uma tentativa da reanálise e devolve o estado da
    /// mídia; `None` quando não havia o que mudar.
    async fn registrar_reanalise_midia(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
        resultado: ResultadoReanalise,
    ) -> Result<Option<String>, DbError>;

    /// Resolve instância/telefone de destino para o envio outbound de uma
    /// mensagem do atendente (elo outbox->outbound, N1.3).
    async fn resolver_destino_envio_outbound(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
    ) -> Result<Option<DestinoEnvioOutbound>, DbError>;

    /// Reprocessamento manual de um dead-letter de outbound (N7.2): RPC
    /// administrativo simples — sem harness automatizado, sob demanda do
    /// operador. Retorna `"reprocessada"` | `"ainda_sem_destino"` | `"nao_encontrada"`.
    async fn reprocessar_dead_letter(
        &self,
        ctx: &RequestContext,
        dead_letter_id: i32,
        traceparent: &str,
    ) -> Result<String, DbError>;

    /// Marca a mensagem outbound como enviada com sucesso, gravando o stanzaId.
    async fn marcar_mensagem_enviada(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
        message_id_whatsapp: &str,
    ) -> Result<(), DbError>;

    /// Marca falha definitiva no envio outbound (após esgotar retries).
    async fn marcar_mensagem_falha_envio(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
    ) -> Result<(), DbError>;

    /// Anexa ponteiro do arquivo, metadados do anexo e análise/resumo de mídia a
    /// uma mensagem já persistida (pipeline de mídia do worker, N6.1/P2a). Campos
    /// `None` não sobrescrevem o valor atual. Owned por causa do `automock`.
    async fn anexar_analise_midia(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
        anexo: AnexoMidia,
    ) -> Result<(), DbError>;

    /// B9 (N10 E1+E2) — grava a análise prévia de uma mensagem e, se o
    /// atendimento ainda não tem assunto, o assunto sugerido. `true` quando o
    /// assunto foi definido agora.
    async fn anexar_analise_mensagem(
        &self,
        ctx: &RequestContext,
        mensagem_id: i32,
        atendimento_id: i32,
        intents: serde_json::Value,
        entidades: serde_json::Value,
        assunto: Option<String>,
    ) -> Result<bool, DbError>;

    /// Lista os fluxos ativos do tenant (setor/nome/descrição) para o Responder (N6.3).
    async fn listar_fluxos_do_tenant(
        &self,
        ctx: &RequestContext,
    ) -> Result<Vec<FluxoDisponivel>, DbError>;

    /// Transfere o atendimento para `fluxo_id`: resolve a etapa inicial do fluxo
    /// destino, sobrescreve fluxo/departamento/etapa e registra o `MovimentoFluxo`
    /// na mesma transação. Transferência automática decidida pela IA (N6.3).
    async fn transferir_atendimento_para_fluxo(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        fluxo_id: i32,
    ) -> Result<TransferenciaFluxoOutcome, DbError>;

    /// Resolve os campos personalizados (globais + do fluxo atual) do
    /// atendimento: já coletados (com valor) e pendentes de extração (sem).
    ///
    /// Já foi input-only, porque o `ResponderResponse` não tinha por onde
    /// devolver o que a IA extraía — o laço ficava aberto e ela perguntava a
    /// mesma coisa em toda mensagem. Agora devolve, e o write-back é o
    /// [`AtendimentoStore::gravar_campos_extraidos`] abaixo.
    async fn resolver_campos_atendimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<CamposAtendimentoDto, DbError>;

    /// C1 — grava o que a IA extraiu, com as guardas que o LLM não tem.
    ///
    /// Cada item passa por cinco filtros, nesta ordem, e cada um existe por um
    /// jeito específico de errar:
    ///
    /// 1. **O slug está no catálogo e ativo** — slug alucinado não vira coluna.
    /// 2. **`extrair_automaticamente`** — campo marcado para não ser extraído
    ///    não é gravado nem que a IA insista.
    /// 3. **O valor casa com o `tipo`** (e, em lista, o id existe em `opcoes`)
    ///    — inválido é descartado, não gravado como texto.
    /// 4. **Confiança >= piso** — abaixo dele o palpite não entra na ficha.
    /// 5. **Não passa por cima de humano** — nem repreenche o que humano
    ///    apagou (ver `upsert_da_ia`).
    ///
    /// Devolve o resumo (recebidos, gravados, descartados por motivo). O
    /// detalhamento é o que permite calibrar o piso: sem ele, "a IA não
    /// preenche" é indistinguível de "a IA preenche errado".
    ///
    /// `piso_confianca` vem da config do tenant (B4): é a mesma
    /// `confianca_minima_automatica` que decide se a resposta precisa de
    /// revisão — um número só para "quando confio na IA".
    ///
    /// `mensagens_origem_ids` é a rajada que a IA leu, na ordem: a frase é
    /// conferida contra o texto delas unido por `\n`. `mensagem_origem_id`
    /// (a última) segue como a origem gravada no valor.
    async fn gravar_campos_extraidos(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        campos: Vec<CampoExtraidoDto>,
        mensagem_origem_id: Option<i32>,
        mensagens_origem_ids: Vec<i32>,
        piso_confianca: f64,
    ) -> Result<ResumoCamposExtraidos, DbError>;

    /// Atualiza a última leitura de sentimento do atendimento, calculada pela IA
    /// a partir de mensagens inbound de texto/transcrição de áudio (N6.5, best-effort).
    async fn atualizar_sentimento(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        nota: i32,
        label: &str,
    ) -> Result<(), DbError>;
}

#[cfg(test)]
mod tests {
    use super::CampoExtraidoDto;

    #[test]
    fn campo_sem_frase_de_origem_vem_vazio_de_ia_antiga() {
        // Um `ia_engine` que ainda não manda `frase_origem` continua
        // compatível: o campo chega vazio e o servidor não grava (V3).
        let json = r#"{"slug":"cliente.cidade","valor_json":"\"Recife\"","confianca":0.9}"#;
        let campo: CampoExtraidoDto = serde_json::from_str(json).unwrap();
        assert_eq!(campo.frase_origem, "");
    }

    #[test]
    fn campo_com_frase_de_origem_preserva_o_trecho() {
        let json = r#"{"slug":"cliente.cidade","valor_json":"\"Recife\"","confianca":0.9,"frase_origem":"moro em Recife"}"#;
        let campo: CampoExtraidoDto = serde_json::from_str(json).unwrap();
        assert_eq!(campo.frase_origem, "moro em Recife");
    }
}
