use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{errors::DbError, security::RequestContext};

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct Atendimento {
    pub id: i32,
    pub tenant_id: Uuid,
    pub contato_id: i32,
    pub departamento_id: Option<i32>,
    pub fluxo_atendimento_id: Option<i32>,
    pub status: String,
    pub etapa_atual_id: Option<i32>,
    pub data_inicio: DateTime<Utc>,
    pub data_fim: Option<DateTime<Utc>>,
    pub data_ultima_mensagem: Option<DateTime<Utc>>,
    pub assunto: Option<String>,
    pub prioridade: String,
    pub atendente_humano_id: Option<i32>,
    pub contexto_conversa: serde_json::Value,
    pub historico_status: serde_json::Value,
    pub tags: serde_json::Value,
    pub avaliacao: Option<i32>,
    pub feedback: Option<String>,
    pub data_primeira_resposta: Option<DateTime<Utc>>,
    pub bot_pode_atender: bool,
    /// Última leitura de sentimento da IA (N6.5); `None` enquanto não avaliado.
    /// Não confundir com `avaliacao`/`feedback` (satisfação informada pelo cliente).
    pub sentimento_nota: Option<i32>,
    pub sentimento_label: Option<String>,
}

/// A tradução entre a coluna do quadro e o estado do atendimento.
///
/// O quadro e o status são duas leituras da mesma coisa: um cartão parado na
/// coluna de finalização com status `fila` é uma contradição que quem opera vê
/// como sistema quebrado. Estas duas funções são o único lugar onde a
/// correspondência mora — cada movimento, em qualquer direção, passa por aqui.
///
/// O vocabulário dos dois lados vem da v1: `TipoEtapa` (fila/trabalho/espera/
/// finalizacao) e `StatusAtendimento` (fila/em_atendimento/pendencia/resolvido/
/// cancelado/arquivado).
pub fn status_do_tipo_etapa(tipo_etapa: &str, nome_etapa: &str) -> Option<&'static str> {
    match tipo_etapa {
        "fila" => Some("fila"),
        "trabalho" => Some("em_atendimento"),
        "espera" => Some("pendencia"),
        // Um fluxo tem mais de uma coluna de finalização — "Resolvido" e
        // "Cancelado" nascem juntas. O tipo diz que a conversa terminou; é o
        // NOME que diz como, e o relatório depende dessa diferença.
        //
        // Regra herdada da v1 (`board_service._aplicar_regras_tipo_etapa`):
        // casa por prefixo para aceitar as variações que o tenant escreve
        // ("Cancelado", "Cancelamento", "Cancelada").
        "finalizacao" => {
            let nome = nome_etapa.to_lowercase();
            if nome.contains("cancel") {
                Some("cancelado")
            } else if nome.contains("arquiv") || nome.contains("archiv") {
                Some("arquivado")
            } else {
                Some("resolvido")
            }
        }
        _ => None,
    }
}

/// O caminho inverso. `cancelado` e `arquivado` também caem na finalização: são
/// fins de linha, e deixá-los sem coluna esconderia o cartão do quadro.
pub fn tipo_etapa_do_status(status: &str) -> Option<&'static str> {
    match status {
        "fila" => Some("fila"),
        "em_atendimento" => Some("trabalho"),
        "pendencia" => Some("espera"),
        "resolvido" | "cancelado" | "arquivado" => Some("finalizacao"),
        _ => None,
    }
}

/// `true` para os status que encerram o atendimento.
///
/// Serve para não reescrever um `cancelado` como `resolvido` só porque o cartão
/// foi arrastado dentro da mesma coluna de finalização — os dois terminam a
/// conversa, mas por motivos diferentes, e o relatório distingue.
pub fn status_e_fim_de_linha(status: &str) -> bool {
    matches!(status, "resolvido" | "cancelado" | "arquivado")
}

#[async_trait]
pub trait AtendimentoRepository: Send + Sync {
    async fn criar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
        departamento_id: Option<i32>,
        fluxo_id: Option<i32>,
        etapa_inicial_id: Option<i32>,
    ) -> Result<Atendimento, DbError>;

    /// Cria um atendimento que **uma pessoa** começou, não uma mensagem que
    /// chegou.
    ///
    /// Difere de [`AtendimentoRepository::criar`] em três pontos, e cada um
    /// tem razão:
    ///
    /// - **`etapa_inicial_id` é obrigatório.** A ingestão cria sem etapa e o
    ///   fluxo é preenchido depois por `COALESCE`; um atendimento sem etapa
    ///   não aparece em coluna nenhuma do quadro — nasceria invisível, o que
    ///   para uma conversa que alguém acabou de abrir é o pior desfecho.
    /// - **`bot_pode_atender = false`.** Alguém decidiu falar com esse
    ///   cliente; o robô não entra no meio de uma conversa que uma pessoa
    ///   começou. O caminho de volta existe e é um clique
    ///   (`definir_bot_da_conversa`).
    /// - **`atendente_humano_id` = quem criou, quando quem criou atende.** A
    ///   coluna aponta para `oraculo_atendente`, não para `auth_user`, e nem
    ///   todo usuário do tenant é atendente: um admin que abre a conversa não
    ///   vira dono dela por isso. Quem resolve o vínculo é o chamador, que tem
    ///   a transação na mão; `None` deixa a conversa na fila, para a
    ///   distribuição normal cuidar.
    async fn criar_manual(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
        fluxo_id: i32,
        etapa_inicial_id: i32,
        departamento_id: Option<i32>,
        atendente_id: Option<i32>,
        assunto: Option<&str>,
    ) -> Result<Atendimento, DbError>;

    /// Quantas conversas foram abertas hoje sem nenhuma mensagem trocada.
    ///
    /// É o retrato do disparo em massa, e só dele: uma conversa que veio de
    /// mensagem recebida já nasce com `data_ultima_mensagem`, e uma que
    /// alguém assumiu também. O que sobra são fichas abertas de propósito e
    /// ainda mudas — exatamente o que o teto do C3 limita.
    async fn contar_abertas_hoje_sem_mensagem(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
    ) -> Result<i64, DbError>;

    async fn buscar_por_id(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<Atendimento>, DbError>;

    async fn listar_por_status(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        status: &str,
        departamento_id: Option<i32>,
        limit: i64,
    ) -> Result<Vec<Atendimento>, DbError>;

    async fn atualizar_status(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        novo_status: &str,
    ) -> Result<(), DbError>;

    async fn atualizar_etapa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        etapa_id: i32,
        atendente_id: Option<i32>,
    ) -> Result<(), DbError>;

    async fn assumir_atendimento(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        atendente_id: i32,
    ) -> Result<(), DbError>;

    /// Atribui o atendimento a um atendente **sem roubar** conversa que já tem
    /// dono (D2).
    ///
    /// `false` no retorno = já havia alguém atendendo, ou o atendimento não
    /// existe. O rodízio nunca tira uma conversa de quem já a pegou: quem está
    /// no meio de um atendimento não pode vê-lo desaparecer da própria fila.
    ///
    /// Não mexe em `status` nem em `bot_pode_atender`: atribuir é dizer de quem
    /// é a conversa, não dizer que ela já começou a ser atendida. Marcar
    /// `em_atendimento` aqui faria o painel mentir sobre quem está trabalhando.
    async fn atribuir_se_livre(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        atendente_id: i32,
    ) -> Result<bool, DbError>;

    /// Liga/desliga a resposta automática da IA **nesta conversa** (D3).
    ///
    /// O caminho de volta que faltava. `assumir_atendimento` desliga o bot, e
    /// nada no servidor devolvia o valor para `true` — uma conversa que passou
    /// por um humano ficava sem bot para sempre, sem tela para reverter.
    ///
    /// Isto **não** enfraquece a regra documentada em [`Self::desatribuir`]:
    /// devolver o cartão continua sem religar sozinho. A diferença é que agora
    /// existe uma ação deliberada para religar, em vez de nenhuma.
    async fn definir_bot_da_conversa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        habilitado: bool,
    ) -> Result<bool, DbError>;

    /// Solta a conversa de quem a estava atendendo, devolvendo-a ao rodízio.
    ///
    /// **Não mexe em `bot_pode_atender`** — regra herdada da v1
    /// (`board_service`, ramo `TipoEtapa.FILA`). Quem desligou o bot foi uma
    /// pessoa, ao assumir a conversa; religá-lo por conta própria ao devolver o
    /// cartão faria o robô voltar a responder um cliente que pediu para falar
    /// com gente.
    async fn desatribuir(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError>;

    /// Acrescenta uma linha à trilha de status do atendimento.
    ///
    /// Mesmo formato da v1 (`adicionar_historico_status`): lista de
    /// `{status, timestamp, observacao}` em `historico_status`. É o que
    /// responde "quem mudou isso, e quando" quando o cliente reclama — o
    /// `status` sozinho só conta o presente.
    async fn registrar_historico_status(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        status: &str,
        observacao: &str,
    ) -> Result<(), DbError>;

    async fn touch_last_message(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError>;

    /// A conversa aberta do contato **neste número** (D4 do plano 47): há uma
    /// por número, como no WhatsApp. `telefone = None` é o contato sem telefone
    /// gravado, em que vale qualquer conversa aberta dele.
    async fn buscar_ativo_por_contato(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
        telefone: Option<&str>,
    ) -> Result<Option<Atendimento>, DbError>;

    /// Posiciona o atendimento na etapa inicial do Kanban, atribuindo fluxo e
    /// departamento padrão quando ainda ausentes e marcando o status como 'fila'.
    /// Usado pela política de ticket/Kanban (WS-2.4).
    async fn atribuir_fluxo_etapa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        fluxo_id: i32,
        departamento_id: Option<i32>,
        etapa_id: i32,
    ) -> Result<(), DbError>;

    /// Transfere o atendimento para outro fluxo (N6.3): SOBRESCREVE fluxo/departamento/
    /// etapa (diferente de `atribuir_fluxo_etapa`, que preserva o fluxo já definido via
    /// COALESCE). Usado pela transferência automática decidida pela IA.
    async fn transferir_fluxo_etapa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        fluxo_id: i32,
        departamento_id: i32,
        etapa_id: i32,
    ) -> Result<(), DbError>;

    /// Atualiza a última leitura de sentimento do atendimento (N6.5, best-effort —
    /// não é `avaliacao`/`feedback` de satisfação do cliente, é a análise da IA
    /// sobre o tom da conversa). Sobrescreve sempre com a leitura mais recente.
    async fn atualizar_sentimento(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        nota: i32,
        label: &str,
    ) -> Result<(), DbError>;

    /// Varredura CROSS-TENANT (scheduler do worker, F4.3b): atendimentos resolvidos,
    /// sem feedback registrado e ainda não marcados como expirados, cuja `data_fim`
    /// ultrapassou o TTL. `ctx` é usado apenas para a checagem de escopo — a consulta
    /// não filtra por tenant (exige pool com BYPASSRLS).
    async fn listar_feedback_vencido(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        limite: i64,
        ttl_horas: i64,
    ) -> Result<Vec<Atendimento>, DbError>;

    /// Marca o atendimento como tendo o feedback expirado (idempotente: chamada
    /// futura para o mesmo id é no-op pois `feedback_expirado_em` já estará setado
    /// e o `listar_feedback_vencido` não o retornará de novo).
    async fn marcar_feedback_expirado(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError>;

    /// N8.5/E3 — registra que a pesquisa de satisfação foi ENVIADA ao contato.
    ///
    /// Sem esta marca não existe diferença observável entre "o cliente não
    /// respondeu" e "nunca foi perguntado" — e era essa ambiguidade que fazia o
    /// expirador marcar como vencido todo atendimento resolvido.
    ///
    /// Idempotente: só grava quando ainda está nulo, para uma reentrega não
    /// reabrir a janela de resposta do contato.
    async fn marcar_feedback_solicitado(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<bool, DbError>;

    /// N8.5/E3 — grava a nota (1..5) e o comentário do contato.
    ///
    /// Só age em atendimento com pesquisa solicitada e ainda sem avaliação: a
    /// mensagem seguinte do contato num atendimento que nunca foi perguntado é
    /// conversa nova, não resposta de pesquisa.
    ///
    /// Devolve `true` quando gravou de fato.
    async fn registrar_avaliacao(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        nota: i32,
        comentario: &str,
    ) -> Result<bool, DbError>;

    /// N8.5/E3 — o atendimento está aguardando resposta da pesquisa?
    ///
    /// `ttl_horas` limita a janela: passado o prazo do expirador, a fala do
    /// contato volta a ser conversa comum.
    async fn aguardando_avaliacao(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        ttl_horas: i64,
    ) -> Result<bool, DbError>;
}

pub struct PostgresAtendimentoRepository;

#[async_trait]
impl AtendimentoRepository for PostgresAtendimentoRepository {
    #[tracing::instrument(skip_all, fields(contato_id = contato_id))]
    async fn criar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
        departamento_id: Option<i32>,
        fluxo_id: Option<i32>,
        etapa_inicial_id: Option<i32>,
    ) -> Result<Atendimento, DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        let row = sqlx::query_as!(
            Atendimento,
            r#"INSERT INTO oraculo_atendimento
                   (tenant_id, contato_id, departamento_id, fluxo_atendimento_id, etapa_atual_id)
               VALUES ($1, $2, $3, $4, $5)
               RETURNING id, tenant_id, contato_id, departamento_id, fluxo_atendimento_id,
                         status, etapa_atual_id, data_inicio, data_fim, data_ultima_mensagem,
                         assunto, prioridade, atendente_humano_id, contexto_conversa,
                         historico_status, tags, avaliacao, feedback,
                         data_primeira_resposta, bot_pode_atender,
                         sentimento_nota, sentimento_label"#,
            ctx.tenant_id,
            contato_id,
            departamento_id,
            fluxo_id,
            etapa_inicial_id
        )
        .fetch_one(&mut **tx)
        .await?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(contato_id = contato_id, fluxo_id = fluxo_id))]
    async fn criar_manual(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
        fluxo_id: i32,
        etapa_inicial_id: i32,
        departamento_id: Option<i32>,
        atendente_id: Option<i32>,
        assunto: Option<&str>,
    ) -> Result<Atendimento, DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        // Os ids vêm da tela: o INSERT só acontece se todos forem do tenant e o
        // contato estiver vivo. A FK sozinha aceitaria os de outra empresa.
        let row = sqlx::query_as::<_, Atendimento>(
            r#"INSERT INTO oraculo_atendimento
                   (tenant_id, contato_id, departamento_id, fluxo_atendimento_id,
                    etapa_atual_id, atendente_humano_id, bot_pode_atender, assunto)
               SELECT c.tenant_id, c.id, $3, f.id, e.id, $6, FALSE, $7
                 FROM oraculo_contato c
                 JOIN oraculo_fluxo_atendimento f ON f.tenant_id = c.tenant_id AND f.id = $4
                 JOIN oraculo_etapa_fluxo e ON e.tenant_id = c.tenant_id AND e.id = $5
                WHERE c.tenant_id = $1 AND c.id = $2 AND c.excluido_em IS NULL
                  AND ($3::int IS NULL OR EXISTS (
                        SELECT 1 FROM oraculo_departamento d
                         WHERE d.tenant_id = c.tenant_id AND d.id = $3))
               RETURNING id, tenant_id, contato_id, departamento_id, fluxo_atendimento_id,
                         status, etapa_atual_id, data_inicio, data_fim, data_ultima_mensagem,
                         assunto, prioridade, atendente_humano_id, contexto_conversa,
                         historico_status, tags, avaliacao, feedback,
                         data_primeira_resposta, bot_pode_atender,
                         sentimento_nota, sentimento_label"#,
        )
        .bind(ctx.tenant_id)
        .bind(contato_id)
        .bind(departamento_id)
        .bind(fluxo_id)
        .bind(etapa_inicial_id)
        .bind(atendente_id)
        .bind(assunto)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(DbError::NotFound)?;
        Ok(row)
    }

    #[tracing::instrument(skip_all)]
    async fn contar_abertas_hoje_sem_mensagem(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
    ) -> Result<i64, DbError> {
        // `date_trunc` no fuso do banco: o teto é diário no relógio do
        // servidor, e não uma janela deslizante de 24 h. Quem esbarrou nele
        // hoje volta a poder amanhã, que é o que se explica na tela.
        let total = sqlx::query_scalar!(
            r#"SELECT COUNT(*) FROM oraculo_atendimento
                WHERE tenant_id = $1
                  AND data_inicio >= date_trunc('day', NOW())
                  AND data_ultima_mensagem IS NULL"#,
            ctx.tenant_id
        )
        .fetch_one(&mut **tx)
        .await?;
        Ok(total.unwrap_or(0))
    }

    #[tracing::instrument(skip_all, fields(id = id))]
    async fn buscar_por_id(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<Atendimento>, DbError> {
        let row = sqlx::query_as!(
            Atendimento,
            r#"SELECT id, tenant_id, contato_id, departamento_id, fluxo_atendimento_id,
                      status, etapa_atual_id, data_inicio, data_fim, data_ultima_mensagem,
                      assunto, prioridade, atendente_humano_id, contexto_conversa,
                      historico_status, tags, avaliacao, feedback,
                      data_primeira_resposta, bot_pode_atender,
                      sentimento_nota, sentimento_label
               FROM oraculo_atendimento
               WHERE tenant_id = $1 AND id = $2"#,
            ctx.tenant_id,
            id
        )
        .fetch_optional(&mut **tx)
        .await?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(status = %status, limit = limit))]
    async fn listar_por_status(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        status: &str,
        departamento_id: Option<i32>,
        limit: i64,
    ) -> Result<Vec<Atendimento>, DbError> {
        listar_do_quadro(
            tx,
            ctx,
            status,
            departamento_id,
            &FiltroDoQuadro::default(),
            limit,
        )
        .await
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, novo_status = %novo_status))]
    async fn atualizar_status(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        novo_status: &str,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        sqlx::query!(
            r#"UPDATE oraculo_atendimento
               SET status = $1::text,
                   data_fim = CASE WHEN $1::text IN ('resolvido','cancelado','arquivado')
                                   THEN NOW() ELSE data_fim END
               WHERE tenant_id = $2 AND id = $3 AND excluido_em IS NULL"#,
            novo_status,
            ctx.tenant_id,
            atendimento_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, etapa_id = etapa_id))]
    async fn atualizar_etapa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        etapa_id: i32,
        atendente_id: Option<i32>,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        sqlx::query!(
            r#"UPDATE oraculo_atendimento
               SET etapa_atual_id = $1,
                   atendente_humano_id = COALESCE($2, atendente_humano_id)
               WHERE tenant_id = $3 AND id = $4"#,
            etapa_id,
            atendente_id,
            ctx.tenant_id,
            atendimento_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, atendente_id = atendente_id))]
    async fn assumir_atendimento(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        atendente_id: i32,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        // Desliga o bot e atribui o atendente humano
        sqlx::query!(
            r#"UPDATE oraculo_atendimento
               SET atendente_humano_id = $1,
                   bot_pode_atender = false,
                   status = 'em_atendimento'
               WHERE tenant_id = $2 AND id = $3 AND excluido_em IS NULL"#,
            atendente_id,
            ctx.tenant_id,
            atendimento_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, atendente_id = atendente_id))]
    async fn atribuir_se_livre(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        atendente_id: i32,
    ) -> Result<bool, DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        let res = sqlx::query!(
            r#"UPDATE oraculo_atendimento
                  SET atendente_humano_id = $1
                WHERE tenant_id = $2 AND id = $3
                  AND atendente_humano_id IS NULL"#,
            atendente_id,
            ctx.tenant_id,
            atendimento_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, habilitado = habilitado))]
    async fn definir_bot_da_conversa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        habilitado: bool,
    ) -> Result<bool, DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        let res = sqlx::query!(
            r#"UPDATE oraculo_atendimento
               SET bot_pode_atender = $1
               WHERE tenant_id = $2 AND id = $3"#,
            habilitado,
            ctx.tenant_id,
            atendimento_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
    async fn desatribuir(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        // `bot_pode_atender` fica como está, de propósito: ver a doc do trait.
        sqlx::query!(
            r#"UPDATE oraculo_atendimento
               SET atendente_humano_id = NULL
               WHERE tenant_id = $1 AND id = $2"#,
            ctx.tenant_id,
            atendimento_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    // `observacao` pode citar o nome de quem agiu: `skip_all`.
    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, status = %status))]
    async fn registrar_historico_status(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        status: &str,
        observacao: &str,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        let entrada = serde_json::json!({
            "status": status,
            "timestamp": chrono::Utc::now().to_rfc3339(),
            "observacao": observacao,
        });
        // `||` no próprio UPDATE em vez de ler-modificar-gravar: duas
        // transições simultâneas sobre o mesmo atendimento perderiam uma
        // linha da trilha se a lista fosse remontada em Rust.
        sqlx::query!(
            r#"UPDATE oraculo_atendimento
                  SET historico_status = COALESCE(historico_status, '[]'::jsonb) || $3::jsonb
                WHERE tenant_id = $1 AND id = $2"#,
            ctx.tenant_id,
            atendimento_id,
            serde_json::Value::Array(vec![entrada])
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
    async fn touch_last_message(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError> {
        sqlx::query!(
            r#"UPDATE oraculo_atendimento
               SET data_ultima_mensagem = NOW()
               WHERE tenant_id = $1 AND id = $2"#,
            ctx.tenant_id,
            atendimento_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(contato_id = contato_id))]
    async fn buscar_ativo_por_contato(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
        telefone: Option<&str>,
    ) -> Result<Option<Atendimento>, DbError> {
        let row = sqlx::query_as::<_, Atendimento>(
            r#"SELECT a.id, a.tenant_id, a.contato_id, a.departamento_id, a.fluxo_atendimento_id,
                      a.status, a.etapa_atual_id, a.data_inicio, a.data_fim, a.data_ultima_mensagem,
                      a.assunto, a.prioridade, a.atendente_humano_id, a.contexto_conversa,
                      a.historico_status, a.tags, a.avaliacao, a.feedback,
                      a.data_primeira_resposta, a.bot_pode_atender,
                      a.sentimento_nota, a.sentimento_label
               FROM oraculo_atendimento a
               JOIN oraculo_contato c ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
               WHERE a.tenant_id = $1 AND a.contato_id = $2 AND a.excluido_em IS NULL
                 AND a.status NOT IN ('resolvido', 'cancelado', 'arquivado')
                 AND ($3::text IS NULL
                      OR telefone_chave(COALESCE(a.telefone_conversa, c.telefone))
                         = telefone_chave($3))
               ORDER BY a.data_inicio DESC
               LIMIT 1"#,
        )
        .bind(ctx.tenant_id)
        .bind(contato_id)
        .bind(telefone)
        .fetch_optional(&mut **tx)
        .await?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, fluxo_id = fluxo_id, etapa_id = etapa_id))]
    async fn atribuir_fluxo_etapa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        fluxo_id: i32,
        departamento_id: Option<i32>,
        etapa_id: i32,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        // Query em runtime (sem macro) para não exigir cache .sqlx no build offline.
        // COALESCE preserva fluxo/departamento já definidos; só preenche quando nulos.
        sqlx::query(
            r#"UPDATE oraculo_atendimento
               SET fluxo_atendimento_id = COALESCE(fluxo_atendimento_id, $1),
                   departamento_id = COALESCE(departamento_id, $2),
                   etapa_atual_id = $3,
                   status = 'fila'
               WHERE tenant_id = $4 AND id = $5"#,
        )
        .bind(fluxo_id)
        .bind(departamento_id)
        .bind(etapa_id)
        .bind(ctx.tenant_id)
        .bind(atendimento_id)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, atendimento_id = atendimento_id, fluxo_id = fluxo_id, etapa_id = etapa_id))]
    async fn transferir_fluxo_etapa(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        fluxo_id: i32,
        departamento_id: i32,
        etapa_id: i32,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
        // Query em runtime (sem macro) para não exigir cache .sqlx no build offline.
        // SOBRESCREVE (sem COALESCE): a transferência muda o fluxo de fato.
        sqlx::query(
            r#"UPDATE oraculo_atendimento
               SET fluxo_atendimento_id = $1,
                   departamento_id = $2,
                   etapa_atual_id = $3,
                   status = 'fila'
               WHERE tenant_id = $4 AND id = $5 AND excluido_em IS NULL"#,
        )
        .bind(fluxo_id)
        .bind(departamento_id)
        .bind(etapa_id)
        .bind(ctx.tenant_id)
        .bind(atendimento_id)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, atendimento_id = atendimento_id, nota = nota))]
    async fn atualizar_sentimento(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        nota: i32,
        label: &str,
    ) -> Result<(), DbError> {
        // Query em runtime (sem macro) para não exigir cache .sqlx no build offline.
        sqlx::query(
            r#"UPDATE oraculo_atendimento
               SET sentimento_nota = $1, sentimento_label = $2
               WHERE tenant_id = $3 AND id = $4"#,
        )
        .bind(nota)
        .bind(label)
        .bind(ctx.tenant_id)
        .bind(atendimento_id)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(limite = limite, ttl_horas = ttl_horas))]
    async fn listar_feedback_vencido(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        limite: i64,
        ttl_horas: i64,
    ) -> Result<Vec<Atendimento>, DbError> {
        ctx.exigir_qualquer(&["operacional:admin"])?;
        // Cross-tenant por desenho (scheduler): exige pool com BYPASSRLS (admin_pool).
        let rows = sqlx::query_as::<_, Atendimento>(
            r#"SELECT id, tenant_id, contato_id, departamento_id, fluxo_atendimento_id,
                      status, etapa_atual_id, data_inicio, data_fim, data_ultima_mensagem,
                      assunto, prioridade, atendente_humano_id, contexto_conversa,
                      historico_status, tags, avaliacao, feedback,
                      data_primeira_resposta, bot_pode_atender,
                      sentimento_nota, sentimento_label
               FROM oraculo_atendimento
               WHERE status = 'resolvido'
                 AND feedback IS NULL
                 AND avaliacao IS NULL
                 AND feedback_expirado_em IS NULL
                 -- N8.5/E3: só expira o que foi de fato PERGUNTADO. Sem esta
                 -- linha, o job marcava como "feedback expirado" todo
                 -- atendimento resolvido — inclusive os que nunca receberam a
                 -- pesquisa, que até a N8.5 eram todos.
                 AND feedback_solicitado_em IS NOT NULL
                 AND data_fim IS NOT NULL
                 AND data_fim < NOW() - ($1 || ' hours')::interval
               ORDER BY data_fim ASC
               LIMIT $2"#,
        )
        .bind(ttl_horas.to_string())
        .bind(limite)
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows)
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, atendimento_id = atendimento_id))]
    async fn marcar_feedback_expirado(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<(), DbError> {
        sqlx::query(
            r#"UPDATE oraculo_atendimento
               SET feedback_expirado_em = NOW()
               WHERE tenant_id = $1 AND id = $2 AND feedback_expirado_em IS NULL"#,
        )
        .bind(ctx.tenant_id)
        .bind(atendimento_id)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, atendimento_id = atendimento_id))]
    async fn marcar_feedback_solicitado(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
    ) -> Result<bool, DbError> {
        let r = sqlx::query(
            r#"UPDATE oraculo_atendimento
               SET feedback_solicitado_em = NOW()
               WHERE tenant_id = $1 AND id = $2 AND feedback_solicitado_em IS NULL"#,
        )
        .bind(ctx.tenant_id)
        .bind(atendimento_id)
        .execute(&mut **tx)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    #[tracing::instrument(
        skip_all,
        fields(tenant_id = %ctx.tenant_id, atendimento_id = atendimento_id, nota = nota)
    )]
    async fn registrar_avaliacao(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        nota: i32,
        comentario: &str,
    ) -> Result<bool, DbError> {
        // O comentário é texto livre do cliente — PII. Fica só na coluna: não
        // entra em span (`skip_all` acima), log, métrica nem descrição de
        // auditoria. O que circula é a nota.
        let r = sqlx::query(
            r#"UPDATE oraculo_atendimento
               SET avaliacao = $3, feedback = NULLIF($4, '')
               WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
                 AND feedback_solicitado_em IS NOT NULL
                 AND avaliacao IS NULL"#,
        )
        .bind(ctx.tenant_id)
        .bind(atendimento_id)
        .bind(nota)
        .bind(comentario)
        .execute(&mut **tx)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, atendimento_id = atendimento_id))]
    async fn aguardando_avaliacao(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        atendimento_id: i32,
        ttl_horas: i64,
    ) -> Result<bool, DbError> {
        let existe: Option<i32> = sqlx::query_scalar(
            r#"SELECT 1
               FROM oraculo_atendimento
               WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
                 AND feedback_solicitado_em IS NOT NULL
                 AND avaliacao IS NULL
                 AND feedback_solicitado_em > NOW() - ($3 || ' hours')::interval"#,
        )
        .bind(ctx.tenant_id)
        .bind(atendimento_id)
        .bind(ttl_horas.to_string())
        .fetch_optional(&mut **tx)
        .await?;
        Ok(existe.is_some())
    }
}

/// B9 (N10 E2) — preenche o assunto do atendimento **só quando está vazio**.
///
/// Nunca sobrescreve o que um humano escreveu. `true` quando gravou.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, atendimento_id = atendimento_id))]
pub async fn definir_assunto_se_vazio(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    assunto: &str,
) -> Result<bool, DbError> {
    let res = sqlx::query(
        r#"UPDATE oraculo_atendimento
           SET assunto = $3
           WHERE tenant_id = $1 AND id = $2
             AND (assunto IS NULL OR btrim(assunto) = '')"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .bind(assunto)
    .execute(&mut **tx)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// O atendimento do contato em curso num instante: o mais recente aberto até
/// ele ou, se o instante for anterior a todos, o primeiro. Excluído não conta.
///
/// É o "atendimento correto" de uma mensagem antiga (histórico do aparelho):
/// ela entra na conversa da época, e não na de hoje. Só conta a conversa do
/// `telefone` por onde a mensagem passou (plano 47).
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id))]
pub async fn atendimento_do_contato_no_instante(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    telefone: &str,
    instante: chrono::DateTime<chrono::Utc>,
) -> Result<Option<i32>, DbError> {
    let row = sqlx::query_as::<_, (i32,)>(
        r#"SELECT a.id FROM oraculo_atendimento a
             JOIN oraculo_contato c ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
           WHERE a.tenant_id = $1 AND a.contato_id = $2 AND a.excluido_em IS NULL
             AND telefone_chave(COALESCE(a.telefone_conversa, c.telefone)) = telefone_chave($4)
           ORDER BY (a.data_inicio <= $3) DESC,
                    CASE WHEN a.data_inicio <= $3 THEN a.data_inicio END DESC,
                    a.data_inicio ASC,
                    a.id ASC
           LIMIT 1"#,
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(instante)
    .bind(telefone)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|(id,)| id))
}

/// P1 — o recorte da lista do quadro, igual ao da v1 (`list_conversations`).
///
/// "Não lida" é a mensagem do CONTATO com `lido = false`. A ingestão grava em
/// `remetente` o telefone de quem escreveu (não a palavra `contato`), então o
/// critério é o mesmo da leitura da thread e da marcação de lidas
/// (`mensagens.rs`): tudo que não é `atendente` nem `bot`. Antes o filtro era
/// `remetente = 'contato'`, que nenhuma linha real satisfazia — o contador
/// ficava sempre em zero e o filtro "só não lidos" esvaziava o quadro.
///
/// Campo vazio/zero = sem filtro. `atendente_id = Some(-1)` é "sem dono": a
/// fila que ninguém assumiu, que na v1 era o filtro mais usado do supervisor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FiltroDoQuadro {
    pub busca: String,
    pub atendente_id: Option<i32>,
    pub somente_nao_lidos: bool,
    pub prioridade: String,
    pub etiqueta_id: Option<i64>,
    /// "minhas conversas": resolvido aqui pelo `user_id` do contexto.
    pub somente_meus: bool,
}

/// Todos os atendimentos **ativos** do tenant (tudo menos `arquivado`).
///
/// É o que o quadro pede quando não filtra por status: as colunas vão de "fila"
/// a "finalização", e listar só `fila` deixava o quadro vazio assim que a
/// conversa andava — que é o estado normal de quem está atendendo. Arquivado
/// fica de fora porque o quadro é o trabalho de agora, não o histórico.
///
/// Ordena pela **última mensagem**, como a v1: o quadro é a fila de quem está
/// esperando resposta, e ordenar pela abertura empurra para baixo justamente a
/// conversa que acabou de receber mensagem.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, limit = limit))]
pub async fn listar_ativos_do_tenant(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    departamento_id: Option<i32>,
    filtro: &FiltroDoQuadro,
    limit: i64,
) -> Result<Vec<Atendimento>, DbError> {
    listar_do_quadro(tx, ctx, "", departamento_id, filtro, limit).await
}

/// Os atendimentos do quadro num recorte. `status` vazio = tudo que não foi
/// arquivado; mais de um status vai separado por vírgula (`fila,pendencia`).
///
/// Uma consulta só para os dois caminhos: enquanto havia duas, pedir um status
/// descartava em silêncio a busca, a prioridade, a etiqueta e o dono.
///
/// O recorte por fluxo (RBAC fino, WS-5a) fica no SQL, antes do `LIMIT`: filtrar
/// depois dele esvaziava o quadro de quem só enxerga um fluxo sempre que as
/// conversas mais recentes eram de outro. Sem fluxo (antes do roteamento), a
/// conversa é visível a todos com o escopo.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, status = status, limit = limit))]
pub async fn listar_do_quadro(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    status: &str,
    departamento_id: Option<i32>,
    filtro: &FiltroDoQuadro,
    limit: i64,
) -> Result<Vec<Atendimento>, DbError> {
    ctx.exigir_qualquer(&["atendimentos:read", "tenant:admin"])?;
    let busca = filtro.busca.trim();
    let status: Vec<&str> = status
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let rows = sqlx::query_as::<_, Atendimento>(
        r#"SELECT a.id, a.tenant_id, a.contato_id, a.departamento_id, a.fluxo_atendimento_id,
                  a.status, a.etapa_atual_id, a.data_inicio, a.data_fim, a.data_ultima_mensagem,
                  a.assunto, a.prioridade, a.atendente_humano_id, a.contexto_conversa,
                  a.historico_status, a.tags, a.avaliacao, a.feedback,
                  a.data_primeira_resposta, a.bot_pode_atender,
                  a.sentimento_nota, a.sentimento_label
           FROM oraculo_atendimento a
           LEFT JOIN oraculo_contato c
             ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
           WHERE a.tenant_id = $1 AND a.excluido_em IS NULL
             AND CASE WHEN cardinality($11::text[]) = 0 THEN a.status <> 'arquivado'
                      ELSE a.status = ANY($11) END
             AND ($12 OR a.fluxo_atendimento_id IS NULL
                  OR a.fluxo_atendimento_id = ANY($13))
             AND ($2::int IS NULL OR a.departamento_id = $2)
             AND ($3 = '' OR strpos(lower(COALESCE(c.nome_contato, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(c.nome_perfil_whatsapp, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(c.telefone, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(a.telefone_conversa, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(a.assunto, '')), lower($3)) > 0
                  OR EXISTS (SELECT 1 FROM oraculo_cliente_contatos bv
                               JOIN oraculo_cliente bc
                                 ON bc.id = bv.cliente_id AND bc.tenant_id = bv.tenant_id
                              WHERE bv.tenant_id = a.tenant_id AND bv.contato_id = a.contato_id
                                AND bc.excluido_em IS NULL
                                AND strpos(texto_de_busca(bc.nome_fantasia),
                                           texto_de_busca($3)) > 0))
             AND ($4::int IS NULL
                  OR ($4 = -1 AND a.atendente_humano_id IS NULL)
                  OR a.atendente_humano_id = $4)
             AND ($5 = '' OR a.prioridade = $5)
             AND (NOT $9 OR a.atendente_humano_id IN (
                   SELECT at.id FROM oraculo_atendente at
                    WHERE at.tenant_id = a.tenant_id AND at.usuario_id = $10))
             AND ($6::int IS NULL OR EXISTS (
                   SELECT 1 FROM atu_etiqueta_atendimento ea
                    WHERE ea.tenant_id = a.tenant_id AND ea.atendimento_id = a.id
                      AND ea.etiqueta_id = $6))
             AND (NOT $7 OR EXISTS (
                   SELECT 1 FROM oraculo_mensagem m
                    WHERE m.tenant_id = a.tenant_id AND m.atendimento_id = a.id
                      AND m.lido = false AND m.remetente NOT IN ('atendente', 'bot')))
           ORDER BY COALESCE(a.data_ultima_mensagem, a.data_inicio) DESC
           LIMIT $8"#,
    )
    .bind(ctx.tenant_id)
    .bind(departamento_id)
    .bind(busca)
    .bind(filtro.atendente_id)
    .bind(filtro.prioridade.trim())
    .bind(filtro.etiqueta_id)
    .bind(filtro.somente_nao_lidos)
    .bind(limit)
    .bind(filtro.somente_meus)
    .bind(ctx.user_id)
    .bind(status)
    .bind(ctx.ve_todos_os_fluxos())
    .bind(&ctx.flow_permissions)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows)
}

/// Política de ticket da ingestão: em qual atendimento entra a mensagem nova do
/// contato. Devolve o atendimento e se ele acabou de ser criado.
///
/// Regra da v1 (doc `00-planejamento-inicial` §10.1/§10.2): só se reaproveita
/// atendimento ATIVO (`fila`, `em_atendimento`, `pendencia`). Encerrado
/// (`resolvido`, `cancelado`, `arquivado`) nunca recebe mensagem nova — quem volta
/// a escrever abre atendimento NOVO, que a política do worker põe na fila.
///
/// Não existe mais reabertura de arquivado: ela trocava só o status para `fila` e
/// deixava o cartão na coluna de finalização, onde a conversa seguia recebendo
/// mensagem como se estivesse resolvida.
///
/// `telefone` é o número por onde a mensagem chegou, como está gravado no
/// contato: a conversa é a daquele número (D4 do plano 47).
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id))]
pub async fn atendimento_para_mensagem_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    telefone: &str,
) -> Result<(Atendimento, bool), DbError> {
    // Trava por número até o fim da transação: duas mensagens simultâneas do
    // mesmo número não podem, cada uma, não achar ativo e criar o seu.
    crate::clientes::contato_numeros::travar(tx, ctx, telefone).await?;
    let repo = PostgresAtendimentoRepository;
    if let Some(ativo) = repo
        .buscar_ativo_por_contato(tx, ctx, contato_id, Some(telefone))
        .await?
    {
        return Ok((ativo, false));
    }
    let novo = repo.criar(tx, ctx, contato_id, None, None, None).await?;
    gravar_telefone_da_conversa(tx, ctx, novo.id, telefone).await?;
    Ok((novo, true))
}

/// A conversa nasce com o número principal do contato (gatilho da 0073); quando
/// ela é de outro número, grava-se o certo.
pub async fn gravar_telefone_da_conversa(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    telefone: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE oraculo_atendimento SET telefone_conversa = $3
          WHERE tenant_id = $1 AND id = $2 AND telefone_conversa IS DISTINCT FROM $3",
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .bind(telefone)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// O que a ingestão precisa saber de uma mensagem que chegou.
#[derive(Debug, Clone)]
pub struct ConversaDaMensagem {
    pub contato_id: i32,
    /// O número da conversa, como está gravado no contato. Pode ser um LID,
    /// quando o provedor nunca disse o telefone.
    pub telefone: String,
    /// Para onde responder: quem escreveu, o telefone já conhecido dele quando
    /// só veio o LID, ou `<lid>@lid` quando não se conhece o telefone.
    pub destino: String,
    pub atendimento: Atendimento,
    pub nova: bool,
    /// F2 (plano 40) — a IA responde a este contato?
    pub ia_ativa: bool,
    /// Contato que acabou de ser marcado como só LID (para a métrica).
    pub lid_novo: bool,
}

/// O contato e a conversa de uma mensagem que chegou por `telefone`, criando o
/// que faltar.
///
/// A trava do número vem antes de procurar o contato: se ele estiver sendo
/// juntado a outro neste instante, a leitura já encontra o dono certo (D5 do
/// plano 47).
///
/// `lid` igual a `telefone` = o provedor só mandou o LID. Se o telefone dele já
/// é conhecido, vale o telefone; senão a conversa nasce no LID, marcada como
/// tal, e nenhuma mensagem se perde.
#[tracing::instrument(
    skip_all,
    name = "contato.resolver_numero",
    fields(
        tenant_id = %ctx.tenant_id,
        contato_id = tracing::field::Empty,
        resultado = tracing::field::Empty,
    )
)]
pub async fn conversa_da_mensagem(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
    lid: Option<&str>,
    push_name: Option<&str>,
) -> Result<ConversaDaMensagem, DbError> {
    use crate::clientes::contato_numeros;
    use crate::clientes::contatos::{
        atualizar_perfil_whatsapp, ia_ativa_do_contato, ContatoRepository,
        PostgresContatoRepository,
    };

    let repo_contato = PostgresContatoRepository;
    let span = tracing::Span::current();
    let so_lid = lid == Some(telefone);
    let conhecido = if so_lid {
        contato_numeros::telefone_do_lid(tx, ctx, telefone).await?
    } else {
        // LID que chegou sem a marca, no lugar do telefone.
        contato_numeros::telefone_por_tras(tx, ctx, telefone).await?
    };
    let telefone = conhecido.as_deref().unwrap_or(telefone);
    contato_numeros::travar(tx, ctx, telefone).await?;
    // Excluído não é encontrado aqui: quem foi excluído e volta a escrever vira
    // contato NOVO, sem o histórico excluído (doc 39).
    let (contato_id, telefone_gravado) =
        match contato_numeros::achar(tx, ctx, telefone, None).await? {
            Some(n) => {
                span.record("resultado", if so_lid { "lid" } else { n.resultado() });
                (n.contato_id, n.telefone)
            }
            None => {
                span.record("resultado", "novo");
                let novo = repo_contato.salvar(tx, ctx, telefone, push_name).await?;
                (novo.id, telefone.to_string())
            }
        };
    span.record("contato_id", contato_id);
    let lid_novo = so_lid
        && conhecido.is_none()
        && contato_numeros::marcar_lid(tx, ctx, contato_id, telefone).await?;
    if lid_novo {
        tracing::warn!(
            contato_id,
            "conversa só com o identificador do WhatsApp, sem o telefone"
        );
    }

    // Inativo que voltou a escrever: é uma pessoa real mandando mensagem, e a
    // conversa precisa aparecer para quem atende.
    let inativo = repo_contato
        .buscar_por_id(tx, ctx, contato_id)
        .await?
        .is_some_and(|c| !c.ativo);
    if inativo {
        repo_contato.desativar(tx, ctx, contato_id, true).await?;
        tracing::info!(contato_id, "contato inativo voltou a escrever; reativado");
    }
    // O nome de perfil acompanha o que o próprio cliente usa no WhatsApp. Só
    // chega aqui o nome de quem escreveu: o worker não repassa o do aparelho do
    // negócio (mensagem enviada por ele).
    if let Some(nome) = push_name.filter(|n| !n.trim().is_empty()) {
        atualizar_perfil_whatsapp(tx, ctx, telefone, Some(nome)).await?;
    }
    let (atendimento, nova) =
        atendimento_para_mensagem_do_contato(tx, ctx, contato_id, &telefone_gravado).await?;
    // F2 — a barreira do contato do worker: lida a cada mensagem, na mesma
    // transação, para o interruptor e o lote valerem já na próxima. Sem linha
    // (não acontece: o contato acabou de ser resolvido) vale "responde", como a
    // instância.
    let ia_ativa = ia_ativa_do_contato(tx, ctx, contato_id)
        .await?
        .unwrap_or(true);
    Ok(ConversaDaMensagem {
        contato_id,
        telefone: telefone_gravado,
        destino: if so_lid && conhecido.is_none() {
            format!("{telefone}@lid")
        } else {
            telefone.to_string()
        },
        atendimento,
        nova,
        ia_ativa,
        lid_novo,
    })
}

/// P3 — o atendimento ativo de um telefone, sem criar nada.
///
/// Serve à presença ("digitando..."), que chega da Evolution identificada só
/// pelo número. Diferente do `ResolveAtendimentoParaContato` da ingestão, aqui
/// **não** se cria contato nem atendimento: ninguém abre uma conversa porque o
/// outro lado encostou no teclado.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
pub async fn buscar_ativo_por_telefone(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
) -> Result<Option<i32>, DbError> {
    let row = sqlx::query_as::<_, (i32,)>(
        r#"SELECT a.id
             FROM oraculo_atendimento a
            WHERE a.tenant_id = $1 AND a.excluido_em IS NULL
              AND (a.telefone_conversa = ANY($2::text[])
                   -- A presença pode trazer só o LID de um telefone conhecido.
                   OR a.telefone_conversa IN (
                        SELECT unnest(ARRAY[wc.jid::text, telefone_variante(wc.jid)])
                          FROM whatsapp_contact wc
                         WHERE wc.tenant_id = $1 AND wc.lid = $3))
              AND a.status NOT IN ('resolvido', 'cancelado', 'arquivado')
            ORDER BY a.data_inicio DESC
            LIMIT 1"#,
    )
    .bind(ctx.tenant_id)
    // F0: a presença chega pelo JID; a linha pode ter o celular em outra forma.
    // A conversa é a daquele número, não a de outro número da mesma pessoa.
    .bind(domain_whatsapp::telefone::variantes(telefone))
    .bind(telefone)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|(id,)| id))
}

/// P4 — a urgência do cartão.
///
/// O conjunto é fechado de propósito: a coluna é texto livre no banco, e um
/// valor fora da lista viraria um cartão que nenhum filtro encontra.
pub const PRIORIDADES: [&str; 4] = ["baixa", "normal", "alta", "urgente"];

#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, prioridade = prioridade))]
pub async fn definir_prioridade(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    prioridade: &str,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
    // A validação do conjunto fechado é do handler, que sabe devolver
    // `Validation` ao cliente; aqui um valor estranho não deve chegar.
    debug_assert!(PRIORIDADES.contains(&prioridade));
    let r = sqlx::query(
        "UPDATE oraculo_atendimento SET prioridade = $1 WHERE tenant_id = $2 AND id = $3",
    )
    .bind(prioridade)
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .execute(&mut **tx)
    .await?;
    Ok(r.rows_affected() > 0)
}

/// P4 — o atendente ligado ao usuário logado, quando existe.
///
/// É o que traduz "atribuir a mim" para um id de atendente: a tela conhece o
/// usuário da sessão, nunca o cadastro de atendentes.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
pub async fn atendente_do_usuario(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
) -> Result<Option<i32>, DbError> {
    let row = sqlx::query_as::<_, (i32,)>(
        "SELECT id FROM oraculo_atendente \
         WHERE tenant_id = $1 AND usuario_id = $2 AND ativo = true LIMIT 1",
    )
    .bind(ctx.tenant_id)
    .bind(ctx.user_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|(id,)| id))
}

/// P4 — uma linha do quadro exportado.
///
/// Traz o nome e o telefone do contato porque um CSV de ids não serve para
/// nada a quem vai abrir a planilha — e é justamente por trazer isso que a
/// exportação é auditada na camada de cima.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LinhaDoQuadro {
    pub id: i32,
    pub contato: Option<String>,
    pub telefone: Option<String>,
    pub assunto: Option<String>,
    pub status: String,
    pub prioridade: String,
    pub atendente: Option<String>,
    pub fluxo: Option<String>,
    pub etapa: Option<String>,
    pub data_inicio: chrono::DateTime<chrono::Utc>,
    pub data_ultima_mensagem: Option<chrono::DateTime<chrono::Utc>>,
    pub nao_lidas: i64,
}

/// P4 — o quadro inteiro (no recorte pedido) para exportação.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
pub async fn exportar_quadro(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    departamento_id: Option<i32>,
    filtro: &FiltroDoQuadro,
    limit: i64,
) -> Result<Vec<LinhaDoQuadro>, DbError> {
    ctx.exigir_qualquer(&["atendimentos:read", "tenant:admin"])?;
    let busca = filtro.busca.trim();
    let rows = sqlx::query_as::<_, LinhaDoQuadro>(
        r#"SELECT a.id,
                  c.nome_contato AS contato,
                  COALESCE(a.telefone_conversa, c.telefone) AS telefone,
                  a.assunto,
                  a.status,
                  a.prioridade,
                  at.nome AS atendente,
                  f.nome AS fluxo,
                  e.nome AS etapa,
                  a.data_inicio,
                  a.data_ultima_mensagem,
                  (SELECT COUNT(*) FROM oraculo_mensagem m
                    WHERE m.tenant_id = a.tenant_id AND m.atendimento_id = a.id
                      AND m.lido = false AND m.remetente NOT IN ('atendente', 'bot')) AS nao_lidas
           FROM oraculo_atendimento a
           LEFT JOIN oraculo_contato c
             ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
           LEFT JOIN oraculo_atendente at
             ON at.id = a.atendente_humano_id AND at.tenant_id = a.tenant_id
           LEFT JOIN oraculo_fluxo_atendimento f
             ON f.id = a.fluxo_atendimento_id AND f.tenant_id = a.tenant_id
           LEFT JOIN oraculo_etapa_fluxo e
             ON e.id = a.etapa_atual_id AND e.tenant_id = a.tenant_id
           WHERE a.tenant_id = $1 AND a.status <> 'arquivado' AND a.excluido_em IS NULL
             AND ($2::int IS NULL OR a.departamento_id = $2)
             AND ($3 = '' OR strpos(lower(COALESCE(c.nome_contato, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(c.nome_perfil_whatsapp, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(c.telefone, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(a.telefone_conversa, '')), lower($3)) > 0
                  OR strpos(lower(COALESCE(a.assunto, '')), lower($3)) > 0
                  OR EXISTS (SELECT 1 FROM oraculo_cliente_contatos bv
                               JOIN oraculo_cliente bc
                                 ON bc.id = bv.cliente_id AND bc.tenant_id = bv.tenant_id
                              WHERE bv.tenant_id = a.tenant_id AND bv.contato_id = a.contato_id
                                AND bc.excluido_em IS NULL
                                AND strpos(texto_de_busca(bc.nome_fantasia),
                                           texto_de_busca($3)) > 0))
             AND (NOT $4 OR a.atendente_humano_id IN (
                   SELECT x.id FROM oraculo_atendente x
                    WHERE x.tenant_id = a.tenant_id AND x.usuario_id = $5))
             AND (NOT $6 OR EXISTS (
                   SELECT 1 FROM oraculo_mensagem m
                    WHERE m.tenant_id = a.tenant_id AND m.atendimento_id = a.id
                      AND m.lido = false AND m.remetente NOT IN ('atendente', 'bot')))
           ORDER BY COALESCE(a.data_ultima_mensagem, a.data_inicio) DESC
           LIMIT $7"#,
    )
    .bind(ctx.tenant_id)
    .bind(departamento_id)
    .bind(busca)
    .bind(filtro.somente_meus)
    .bind(ctx.user_id)
    .bind(filtro.somente_nao_lidos)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows)
}

/// P5 — um acontecimento da vida do atendimento, já pronto para a tela.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EventoDaTimeline {
    pub tipo: String,
    pub quando: chrono::DateTime<chrono::Utc>,
    pub descricao: String,
    pub autor: Option<String>,
    pub automatico: bool,
}

/// P5 — a linha do tempo do atendimento.
///
/// Junta numa consulta só o que estava espalhado por quatro tabelas. É um
/// `UNION ALL` e não quatro chamadas porque a tela desenha uma lista ordenada:
/// fundir no cliente daria a mesma coisa com quatro idas ao banco e a chance
/// de mostrar metade da história enquanto a outra metade não chegou.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
pub async fn listar_timeline(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
) -> Result<Vec<EventoDaTimeline>, DbError> {
    super::mensagens::exigir_leitura_da_conversa(tx, ctx, atendimento_id).await?;
    let rows = sqlx::query_as::<_, EventoDaTimeline>(
        r#"
        SELECT 'aberto' AS tipo,
               a.data_inicio AS quando,
               COALESCE(NULLIF(a.assunto, ''), 'Conversa iniciada') AS descricao,
               NULL::varchar AS autor,
               true AS automatico
          FROM oraculo_atendimento a
         WHERE a.tenant_id = $1 AND a.id = $2

        UNION ALL

        SELECT 'movido',
               m.data_movimento,
               COALESCE(eo.nome, 'início') || ' → ' || COALESCE(ed.nome, '?')
                 || COALESCE(' (' || NULLIF(m.motivo, '') || ')', ''),
               ad.nome,
               m.automatico
          FROM oraculo_movimento_fluxo m
          LEFT JOIN oraculo_etapa_fluxo eo
            ON eo.id = m.etapa_origem_id AND eo.tenant_id = m.tenant_id
          LEFT JOIN oraculo_etapa_fluxo ed
            ON ed.id = m.etapa_destino_id AND ed.tenant_id = m.tenant_id
          LEFT JOIN oraculo_atendente ad
            ON ad.id = m.atendente_destino_id AND ad.tenant_id = m.tenant_id
         WHERE m.tenant_id = $1 AND m.atendimento_id = $2

        UNION ALL

        SELECT 'nota', n.criado_em, n.texto, at.nome, false
          FROM atu_nota n
          LEFT JOIN oraculo_atendente at
            ON at.id = n.criado_por_id AND at.tenant_id = n.tenant_id
         WHERE n.tenant_id = $1 AND n.atendimento_id = $2 AND n.excluido_em IS NULL

        UNION ALL

        SELECT 'etiqueta', ea.aplicada_em, e.nome, ap.nome, false
          FROM atu_etiqueta_atendimento ea
          JOIN atu_etiqueta e
            ON e.id = ea.etiqueta_id AND e.tenant_id = ea.tenant_id
          LEFT JOIN oraculo_atendente ap
            ON ap.id = ea.aplicada_por_id AND ap.tenant_id = ea.tenant_id
         WHERE ea.tenant_id = $1 AND ea.atendimento_id = $2 AND e.excluido_em IS NULL

        UNION ALL

        SELECT 'encerrado', a.data_fim, 'Atendimento ' || a.status, NULL::varchar, false
          FROM oraculo_atendimento a
         WHERE a.tenant_id = $1 AND a.id = $2 AND a.data_fim IS NOT NULL

        ORDER BY quando ASC
        "#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows)
}

/// P5 — as outras conversas do mesmo contato, da mais recente para a antiga.
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn listar_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    limit: i64,
) -> Result<Vec<Atendimento>, DbError> {
    ctx.exigir_qualquer(&["atendimentos:read", "tenant:admin"])?;
    let rows = sqlx::query_as::<_, Atendimento>(
        r#"SELECT id, tenant_id, contato_id, departamento_id, fluxo_atendimento_id,
                  status, etapa_atual_id, data_inicio, data_fim, data_ultima_mensagem,
                  assunto, prioridade, atendente_humano_id, contexto_conversa,
                  historico_status, tags, avaliacao, feedback,
                  data_primeira_resposta, bot_pode_atender,
                  sentimento_nota, sentimento_label
             FROM oraculo_atendimento
            WHERE tenant_id = $1 AND contato_id = $2 AND excluido_em IS NULL
            ORDER BY data_inicio DESC
            LIMIT $3"#,
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows)
}

/// P6 — carimba a primeira resposta do atendimento, uma vez só.
///
/// A coluna `data_primeira_resposta` existe desde a 0006, é lida em cinco
/// consultas e nunca foi escrita: o SLA do painel media o vazio. O `WHERE ...
/// IS NULL` é o que garante "uma vez": a segunda resposta do mesmo atendimento
/// não move o carimbo, e a conta do tempo continua sendo do primeiro retorno.
///
/// Vale para atendente **e** bot, como na v1: para quem está esperando, quem
/// respondeu primeiro importa menos do que ter sido respondido.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
pub async fn marcar_primeira_resposta(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
) -> Result<bool, DbError> {
    let r = sqlx::query(
        r#"UPDATE oraculo_atendimento
              SET data_primeira_resposta = NOW()
            WHERE tenant_id = $1 AND id = $2 AND data_primeira_resposta IS NULL"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .execute(&mut **tx)
    .await?;
    Ok(r.rows_affected() > 0)
}

/// P6 — a mediana do tempo de primeira resposta, em segundos, nas últimas
/// 24 horas.
///
/// Mediana e não média: uma conversa esquecida no fim de semana levaria a
/// média para as alturas e esconderia o atendimento normal do dia.
#[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
pub async fn mediana_primeira_resposta_24h(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
) -> Result<Option<i32>, DbError> {
    let row = sqlx::query_as::<_, (Option<f64>,)>(
        r#"SELECT PERCENTILE_CONT(0.5) WITHIN GROUP (
                    ORDER BY EXTRACT(EPOCH FROM (data_primeira_resposta - data_inicio))
                  )
             FROM oraculo_atendimento
            WHERE tenant_id = $1
              AND excluido_em IS NULL
              AND data_primeira_resposta IS NOT NULL
              AND data_inicio > NOW() - INTERVAL '24 hours'"#,
    )
    .bind(ctx.tenant_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.and_then(|(v,)| v).map(|v| v.round() as i32))
}

/// P13 — o contato de cada cartão do quadro.
///
/// O resumo do atendimento nunca levou nome nem telefone: o cartão mostrava
/// `Contato #id`. `nome` cai para o nome de perfil do WhatsApp quando ninguém
/// cadastrou um, e fica vazio quando nem isso existe — a tela então mostra o
/// telefone.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct ContatoDoQuadro {
    pub atendimento_id: i32,
    pub nome: String,
    pub telefone: String,
    /// P6 — chave do avatar no R2 (`contatos/{id}/avatar-{sha8}.jpg`), vazia
    /// quando não há foto. A URL assinada é montada pelo `runtime_api`.
    pub foto_chave: String,
    /// P6 — última verificação da foto; o `runtime_api` pede a sincronização
    /// ao worker quando venceu (ou nunca houve).
    pub foto_verificada_em: Option<DateTime<Utc>>,
    /// P16 — a IA respondeu abaixo da confiança automática e ninguém conferiu.
    /// Vem por aqui, e não no `Atendimento`, porque aquele struct é lido por
    /// consultas com macro, e o cache `.sqlx` não conhece a coluna nova.
    pub revisao_pendente: bool,
    /// Prévia da última mensagem, em uma linha e cortada — o cartão do
    /// workspace mostra o que foi dito por último sem abrir a conversa.
    /// Vazia em mídia sem legenda: a tela usa o `ultima_mensagem_tipo`.
    pub ultima_mensagem: String,
    pub ultima_mensagem_tipo: String,
    /// `contato`, `bot` ou `atendente` — o cartão marca o que foi enviado.
    pub ultima_mensagem_remetente: String,
    /// Nome do atendente humano atribuído; vazio quando ninguém assumiu.
    pub atendente_nome: String,
    /// F2 (plano 47) — a empresa principal do contato; vazia sem vínculo.
    pub empresa: String,
    /// F3 (plano 47) — o contato tem mais de um número: o cartão mostra também o
    /// final do `telefone`, que é o da conversa (D9).
    pub varios_numeros: bool,
}

#[tracing::instrument(skip_all, fields(quantidade = ids.len()))]
pub async fn contatos_do_quadro(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    ids: &[i32],
) -> Result<Vec<ContatoDoQuadro>, DbError> {
    ctx.exigir_qualquer(&["atendimentos:read", "tenant:admin"])?;
    let rows = sqlx::query_as::<_, ContatoDoQuadro>(concat!(
        r#"SELECT a.id AS atendimento_id,
                  COALESCE(NULLIF(TRIM(c.nome_contato), ''),
                           NULLIF(TRIM(c.nome_perfil_whatsapp), ''), '') AS nome,
                  COALESCE(a.telefone_conversa, c.telefone, '') AS telefone,
                  COALESCE(c.foto_perfil, '') AS foto_chave,
                  c.foto_verificada_em,
                  a.revisao_pendente,
                  COALESCE(LEFT(TRIM(REGEXP_REPLACE(m.conteudo, '\s+', ' ', 'g')), 160), '')
                      AS ultima_mensagem,
                  COALESCE(m.tipo, '') AS ultima_mensagem_tipo,
                  COALESCE(m.remetente, '') AS ultima_mensagem_remetente,
                  COALESCE(at.nome, '') AS atendente_nome, "#,
        crate::empresa_do_contato!(),
        r#" AS empresa,
                  (SELECT COUNT(*) > 1 FROM oraculo_contato_telefone vt
                    WHERE vt.tenant_id = c.tenant_id AND vt.contato_id = c.id
                      AND vt.excluido_em IS NULL) AS varios_numeros
             FROM oraculo_atendimento a
             JOIN oraculo_contato c
               ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
             LEFT JOIN oraculo_atendente at
               ON at.id = a.atendente_humano_id AND at.tenant_id = a.tenant_id
             -- A última mensagem de cada cartão: um passo no índice
             -- (tenant_id, atendimento_id, timestamp).
             LEFT JOIN LATERAL (
                   SELECT mm.conteudo, mm.tipo, mm.remetente
                     FROM oraculo_mensagem mm
                    WHERE mm.tenant_id = a.tenant_id AND mm.atendimento_id = a.id
                    ORDER BY mm.timestamp DESC, mm.id DESC
                    LIMIT 1
             ) m ON TRUE
            WHERE a.tenant_id = $1 AND a.id = ANY($2)"#
    ))
    .bind(ctx.tenant_id)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows)
}

/// P13 — o contato de um atendimento, com a data da última consulta da foto.
///
/// P6 — `foto_chave` é a chave do avatar no R2 (vazia = sem foto). A URL do
/// CDN do WhatsApp não é mais lida nem devolvida: ela expira em horas.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct ContatoComFoto {
    pub contato_id: i32,
    pub nome: String,
    pub telefone: String,
    pub foto_chave: String,
    pub foto_verificada_em: Option<DateTime<Utc>>,
    pub email: String,
    pub nome_perfil_whatsapp: String,
    pub cargo: String,
    pub segmento: String,
    pub observacoes: String,
    /// Campos que a IA preencheu a partir da conversa (ex.: `email`).
    pub campos_pela_ia: Vec<String>,
    /// 0 = o contato não está vinculado a nenhum cliente.
    pub cliente_id: i32,
    pub cliente_nome: String,
    /// F2 — a IA responde a este contato? A ficha avisa quando está desligada.
    pub ia_ativa: bool,
    /// F1 (plano 47) — o setor da pessoa, todos os e-mails e os números.
    pub setor: String,
    pub emails: serde_json::Value,
    pub numeros: serde_json::Value,
    /// F2 — as empresas vivas, a principal primeiro.
    pub empresas: serde_json::Value,
}

#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
pub async fn contato_do_atendimento(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
) -> Result<Option<ContatoComFoto>, DbError> {
    ctx.exigir_qualquer(&["atendimentos:read", "tenant:admin"])?;
    let row = sqlx::query_as::<_, ContatoComFoto>(concat!(
        "SELECT c.id AS contato_id,
                  COALESCE(NULLIF(TRIM(c.nome_contato), ''),
                           NULLIF(TRIM(c.nome_perfil_whatsapp), ''), '') AS nome,
                  COALESCE(a.telefone_conversa, c.telefone, '') AS telefone,
                  COALESCE(c.foto_perfil, '') AS foto_chave,
                  c.foto_verificada_em,
                  COALESCE(c.email, '') AS email,
                  COALESCE(c.nome_perfil_whatsapp, '') AS nome_perfil_whatsapp,
                  COALESCE(c.cargo, '') AS cargo,
                  COALESCE(c.segmento, '') AS segmento,
                  COALESCE(c.observacoes, '') AS observacoes,
                  COALESCE(c.campos_pela_ia, '{}') AS campos_pela_ia,
                  COALESCE(cl.id, 0) AS cliente_id,
                  COALESCE(cl.nome_fantasia, '') AS cliente_nome,
                  c.ia_ativa,
                  COALESCE(c.setor, '') AS setor, ",
        crate::emails_do_contato!(),
        " AS emails, ",
        crate::numeros_do_contato!(),
        " AS numeros, ",
        crate::empresas_do_contato!(),
        " AS empresas
             FROM oraculo_atendimento a
             JOIN oraculo_contato c
               ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
             LEFT JOIN LATERAL (
                 SELECT cli.id, cli.nome_fantasia
                   FROM oraculo_cliente_contatos cc
                   JOIN oraculo_cliente cli
                     ON cli.id = cc.cliente_id AND cli.tenant_id = cc.tenant_id
                  WHERE cc.contato_id = c.id AND cc.tenant_id = c.tenant_id
                    AND cli.excluido_em IS NULL
                  ORDER BY cc.principal DESC, cli.id
                  LIMIT 1
             ) cl ON TRUE
            WHERE a.tenant_id = $1 AND a.id = $2"
    ))
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row)
}

/// P6 — o que a sincronização da foto concluiu sobre o contato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FotoDoContato {
    /// O binário foi gravado no R2 com esta chave.
    Chave(String),
    /// O provedor respondeu que não há foto (ou a privacidade a esconde): a
    /// chave anterior é apagada.
    SemFoto,
    /// A consulta aconteceu, mas a foto não serviu (host recusado, grande
    /// demais, tipo recusado): a chave anterior fica, só a data anda.
    SoVerificada,
}

/// P6 — grava o resultado da sincronização da foto.
///
/// A chave do R2 vai para `foto_perfil` (VARCHAR(255)); `foto_perfil_url_origem`
/// é sempre zerada — a URL do CDN do WhatsApp expira em horas e carrega token,
/// não pode ficar no banco. `foto_verificada_em` anda em todos os casos (é o
/// freio da sincronização).
///
/// Devolve `true` quando a chave mudou (é o que decide publicar
/// `contato.foto_atualizada`); `false` quando ficou igual ou o contato não é
/// deste tenant.
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn registrar_foto_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    foto: &FotoDoContato,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["atendimentos:read", "tenant:admin"])?;
    let (chave, apagar) = match foto {
        FotoDoContato::Chave(c) => (c.as_str(), false),
        FotoDoContato::SemFoto => ("", true),
        FotoDoContato::SoVerificada => ("", false),
    };
    // A CTE lê a chave de antes na mesma linha travada: o RETURNING enxerga o
    // valor novo em `c` e o antigo em `antes`.
    let row = sqlx::query_as::<_, (bool,)>(
        r#"WITH antes AS (
               SELECT id, foto_perfil
                 FROM oraculo_contato
                WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
                FOR UPDATE
           )
           UPDATE oraculo_contato c
              SET foto_perfil = CASE WHEN $4 THEN NULL
                                     ELSE COALESCE(NULLIF($3, ''), c.foto_perfil) END,
                  foto_perfil_url_origem = NULL,
                  foto_verificada_em = NOW()
             FROM antes
            WHERE c.tenant_id = $1 AND c.id = antes.id
        RETURNING (antes.foto_perfil IS DISTINCT FROM c.foto_perfil)"#,
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(chave)
    .bind(apagar)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.is_some_and(|(alterada,)| alterada))
}

/// P6 — por onde e com que número buscar a foto do contato.
///
/// Vale o número principal (D19 do plano 47), pela conexão em que ele escreveu
/// (`conexao_da_conversa`, migração 0073).
/// `None` = contato de outro tenant, sem telefone ou sem conexão ativa.
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn destino_da_foto_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Option<(i64, String)>, DbError> {
    ctx.exigir_qualquer(&["atendimentos:read", "tenant:admin"])?;
    let row = sqlx::query_as::<_, (i64, String)>(
        r#"SELECT wc.instance_id::bigint, oc.telefone
             FROM oraculo_contato oc
             CROSS JOIN LATERAL (
                 SELECT conexao_da_conversa(oc.tenant_id, oc.id, oc.telefone) AS instance_id
             ) wc
            WHERE oc.tenant_id = $1 AND oc.id = $2
              AND oc.excluido_em IS NULL
              AND oc.telefone IS NOT NULL AND oc.telefone <> ''
              AND wc.instance_id IS NOT NULL
            LIMIT 1"#,
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row)
}

/// P16 — liga ou desliga a marca "revisar" do cartão.
///
/// `false` no retorno = nada mudou (já estava assim, ou o atendimento não é
/// deste tenant); quem chama não audita o que não aconteceu.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id, pendente = pendente))]
pub async fn definir_revisao_pendente(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    pendente: bool,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
    let r = sqlx::query(
        r#"UPDATE oraculo_atendimento
              SET revisao_pendente = $3
            WHERE tenant_id = $1 AND id = $2 AND revisao_pendente IS DISTINCT FROM $3"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .bind(pendente)
    .execute(&mut **tx)
    .await?;
    Ok(r.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A regra que decide o desfecho de um atendimento encerrado.
    ///
    /// Vale a pena travar: um fluxo nasce com duas colunas de finalização
    /// ("Resolvido" e "Cancelado"), e tratá-las igual apagaria a diferença
    /// entre um atendimento concluído e um desistido — que é exatamente o que
    /// o relatório de operação precisa distinguir.
    #[test]
    fn nome_da_coluna_decide_o_desfecho_da_finalizacao() {
        assert_eq!(
            status_do_tipo_etapa("finalizacao", "Resolvido"),
            Some("resolvido")
        );
        assert_eq!(
            status_do_tipo_etapa("finalizacao", "Cancelado"),
            Some("cancelado")
        );
        assert_eq!(
            status_do_tipo_etapa("finalizacao", "Arquivado"),
            Some("arquivado")
        );
    }

    #[test]
    fn a_regra_do_nome_aceita_as_variacoes_que_o_tenant_escreve() {
        // Casa por trecho, não por igualdade: quem renomeia a coluna escreve
        // "Cancelamento", "Cancelados", "CANCELADO".
        for nome in [
            "Cancelamento",
            "cancelados",
            "CANCELADO",
            "Pedido cancelado",
        ] {
            assert_eq!(
                status_do_tipo_etapa("finalizacao", nome),
                Some("cancelado"),
                "nome: {nome}"
            );
        }
    }

    #[test]
    fn finalizacao_com_nome_qualquer_resolve() {
        // O padrão é resolver: encerrar sem dizer o contrário é conclusão.
        assert_eq!(
            status_do_tipo_etapa("finalizacao", "Entregue"),
            Some("resolvido")
        );
        assert_eq!(status_do_tipo_etapa("finalizacao", ""), Some("resolvido"));
    }

    #[test]
    fn os_demais_tipos_ignoram_o_nome() {
        // Só a finalização tem mais de um desfecho; renomear a fila não muda
        // o que ela significa.
        assert_eq!(status_do_tipo_etapa("fila", "Cancelado"), Some("fila"));
        assert_eq!(
            status_do_tipo_etapa("trabalho", "Cancelado"),
            Some("em_atendimento")
        );
        assert_eq!(
            status_do_tipo_etapa("espera", "Arquivado"),
            Some("pendencia")
        );
    }

    #[test]
    fn tipo_desconhecido_nao_muda_status() {
        // A coluna é VARCHAR(20): uma linha antiga com valor fora do
        // vocabulário não deve mexer no estado do atendimento.
        assert_eq!(status_do_tipo_etapa("inventado", "x"), None);
    }

    #[test]
    fn o_caminho_de_volta_leva_todo_fim_de_linha_a_finalizacao() {
        // Cancelado e arquivado precisam de coluna: sem ela o cartão sumiria
        // do quadro.
        for status in ["resolvido", "cancelado", "arquivado"] {
            assert_eq!(tipo_etapa_do_status(status), Some("finalizacao"));
        }
        assert_eq!(tipo_etapa_do_status("fila"), Some("fila"));
        assert_eq!(tipo_etapa_do_status("em_atendimento"), Some("trabalho"));
        assert_eq!(tipo_etapa_do_status("pendencia"), Some("espera"));
    }

    #[test]
    fn fim_de_linha_cobre_os_tres_desfechos() {
        assert!(status_e_fim_de_linha("resolvido"));
        assert!(status_e_fim_de_linha("cancelado"));
        assert!(status_e_fim_de_linha("arquivado"));
        assert!(!status_e_fim_de_linha("em_atendimento"));
        assert!(!status_e_fim_de_linha("pendencia"));
        assert!(!status_e_fim_de_linha("fila"));
    }
}
