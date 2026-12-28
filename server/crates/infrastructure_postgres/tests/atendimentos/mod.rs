mod acesso_historico;
mod encaminhamento;
mod ficha;
mod quadro;
mod reanalise_midia;
mod sugestao_escrita;

use crate::common::{
    configurar_tenant_transacao, criar_contexto_teste, criar_tenant_para_teste, obter_pool_teste,
};
use infrastructure_postgres::{
    atendimentos::{
        atendimentos::{
            atendimento_para_mensagem_do_contato, AtendimentoRepository,
            PostgresAtendimentoRepository,
        },
        campos::{
            CampoPersonalizadoRepository, PostgresCampoPersonalizadoRepository,
            PostgresValorCampoRepository, ValorCampoRepository,
        },
        etiquetas::{
            EtiquetaRepository, NotaRepository, PostgresEtiquetaRepository, PostgresNotaRepository,
        },
        mensagens::{MensagemRepository, NovaMensagem, PostgresMensagemRepository},
        movimentos::{MovimentoFluxoRepository, PostgresMovimentoFluxoRepository},
    },
    clientes::contatos::{ContatoRepository, PostgresContatoRepository},
    operacional::{
        departamentos::{DepartamentoRepository, PostgresDepartamentoRepository},
        fluxos::{
            EtapaFluxoRepository, FluxoAtendimentoRepository, PostgresEtapaFluxoRepository,
            PostgresFluxoAtendimentoRepository,
        },
    },
    RequestContext,
};

#[tokio::test]
async fn test_atendimento_workflow_and_messages() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let depto_repo = PostgresDepartamentoRepository;
    let fluxo_repo = PostgresFluxoAtendimentoRepository;
    let etapa_repo = PostgresEtapaFluxoRepository;
    let contato_repo = PostgresContatoRepository;
    let atendimento_repo = PostgresAtendimentoRepository;
    let mensagem_repo = PostgresMensagemRepository;
    let movimento_repo = PostgresMovimentoFluxoRepository;

    // 1. Setup Tenant e Cadastros Iniciais
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Atendimentos").await;

    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let depto = depto_repo
        .criar(&mut tx, &ctx, "Suporte", None)
        .await
        .unwrap();
    let fluxo = fluxo_repo
        .criar(&mut tx, &ctx, depto.id, "Fluxo A", None)
        .await
        .unwrap();
    let etapa_fila = etapa_repo
        .criar(&mut tx, &ctx, fluxo.id, "Fila", 1, "fila", None)
        .await
        .unwrap();
    let etapa_trab = etapa_repo
        .criar(&mut tx, &ctx, fluxo.id, "Trab", 2, "trabalho", None)
        .await
        .unwrap();
    let contato = contato_repo
        .salvar(&mut tx, &ctx, "5511999992222", Some("Cliente Fila"))
        .await
        .unwrap();

    // 2. Criar Atendimento
    let atendimento = atendimento_repo
        .criar(
            &mut tx,
            &ctx,
            contato.id,
            Some(depto.id),
            Some(fluxo.id),
            Some(etapa_fila.id),
        )
        .await
        .expect("Falha ao criar atendimento");

    assert_eq!(atendimento.contato_id, contato.id);
    assert_eq!(atendimento.status, "fila");
    assert_eq!(atendimento.etapa_atual_id, Some(etapa_fila.id));

    // 3. Criar Mensagens e Citadas
    let msg1 = mensagem_repo
        .criar(
            &mut tx,
            &ctx,
            NovaMensagem {
                message_id_whatsapp: Some("msg-id-1"),
                ..NovaMensagem::nova(atendimento.id, "chat", "Olá, preciso de suporte", "contato")
            },
        )
        .await
        .expect("Falha ao criar mensagem 1");
    assert_eq!(msg1.conteudo, "Olá, preciso de suporte");
    // Sem `ja_entregue`, a mensagem nasce pendente (default do schema).
    assert_eq!(msg1.status_envio, "pending");

    // O stanzaId é a chave de idempotência da ingestão: a busca por ele tem de
    // devolver exatamente a mensagem gravada.
    let achada = mensagem_repo
        .buscar_por_whatsapp_id(&mut tx, &ctx, "msg-id-1")
        .await
        .unwrap()
        .expect("deveria achar a mensagem pelo stanzaId");
    assert_eq!(achada.id, msg1.id);
    assert!(mensagem_repo
        .buscar_por_whatsapp_id(&mut tx, &ctx, "stanza-que-nao-existe")
        .await
        .unwrap()
        .is_none());

    // Resposta citando a primeira mensagem
    let msg2 = mensagem_repo
        .criar(
            &mut tx,
            &ctx,
            NovaMensagem {
                message_id_whatsapp: Some("msg-id-2"),
                mensagem_citada_id: Some(msg1.id),
                // Mensagem que o atendente digitou no celular (fromMe): já saiu
                // pelo WhatsApp, então NÃO pode nascer pendente de envio.
                ja_entregue: true,
                ..NovaMensagem::nova(
                    atendimento.id,
                    "chat",
                    "Pois não, em que posso ajudar?",
                    "atendente",
                )
            },
        )
        .await
        .unwrap();
    assert_eq!(msg2.mensagem_citada_id, Some(msg1.id));
    // Mensagem de humano NAO e marcada como gerada por IA.
    assert!(!msg2.gerado_por_ia);
    assert_eq!(msg2.status_envio, "sent");

    // N6.2: mensagem do assistente virtual e persistida no thread (para o atendente
    // ver o que o bot respondeu e para o proprio bot ter memoria das suas falas) e
    // o remetente "bot" deriva `gerado_por_ia = true` no INSERT.
    let msg_bot = mensagem_repo
        .criar(
            &mut tx,
            &ctx,
            NovaMensagem::nova(
                atendimento.id,
                "texto",
                "Ola! Sou o assistente virtual.",
                infrastructure_postgres::atendimentos::mensagens::REMETENTE_BOT,
            ),
        )
        .await
        .unwrap();
    assert!(msg_bot.gerado_por_ia);

    // Registrar resposta de bot
    mensagem_repo
        .registrar_resposta_bot(&mut tx, &ctx, msg1.id, "Resposta IA automática", Some(0.95))
        .await
        .unwrap();

    // Marcar como lidas
    mensagem_repo
        .marcar_como_lida(&mut tx, &ctx, atendimento.id)
        .await
        .unwrap();

    // Listar mensagens
    let msgs = mensagem_repo
        .listar_por_atendimento(&mut tx, &ctx, atendimento.id, 10, 0)
        .await
        .unwrap();
    assert_eq!(msgs.len(), 3); // contato + atendente + bot
    assert_eq!(msgs[0].id, msg1.id);
    assert!(msgs[0].respondida);
    assert_eq!(
        msgs[0].resposta_bot.as_deref(),
        Some("Resposta IA automática")
    );

    // 4. Testar Movimentação de Etapa
    let mov1 = movimento_repo
        .criar(
            &mut tx,
            &ctx,
            atendimento.id,
            Some(etapa_fila.id),
            etapa_trab.id,
            None,
            Some("Atendimento assumido pelo atendente"),
            false,
        )
        .await
        .expect("Falha ao criar movimento");

    assert_eq!(mov1.etapa_origem_id, Some(etapa_fila.id));
    assert_eq!(mov1.etapa_destino_id, etapa_trab.id);

    // Listar movimentos
    let movimentos = movimento_repo
        .listar_por_atendimento(&mut tx, &ctx, atendimento.id)
        .await
        .unwrap();
    assert_eq!(movimentos.len(), 1);
    assert_eq!(movimentos[0].id, mov1.id);

    // Atualizar status e etapa
    atendimento_repo
        .atualizar_etapa(&mut tx, &ctx, atendimento.id, etapa_trab.id, None)
        .await
        .unwrap();
    atendimento_repo
        .atualizar_status(&mut tx, &ctx, atendimento.id, "em_atendimento")
        .await
        .unwrap();

    let atendimento_pos = atendimento_repo
        .buscar_por_id(&mut tx, &ctx, atendimento.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(atendimento_pos.status, "em_atendimento");
    assert_eq!(atendimento_pos.etapa_atual_id, Some(etapa_trab.id));
    assert!(atendimento_pos.atendente_humano_id.is_none());

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn test_campos_personalizados_etiquetas_e_notas() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let depto_repo = PostgresDepartamentoRepository;
    let contato_repo = PostgresContatoRepository;
    let atendimento_repo = PostgresAtendimentoRepository;
    let campo_repo = PostgresCampoPersonalizadoRepository;
    let valor_repo = PostgresValorCampoRepository;
    let etiqueta_repo = PostgresEtiquetaRepository;
    let nota_repo = PostgresNotaRepository;

    // Setup Tenant, Contato e Atendimento
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Campos Etiquetas").await;

    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let depto = depto_repo
        .criar(&mut tx, &ctx, "Suporte", None)
        .await
        .unwrap();
    let contato = contato_repo
        .salvar(&mut tx, &ctx, "5511999993333", Some("Cliente Campos"))
        .await
        .unwrap();
    let atendimento = atendimento_repo
        .criar(&mut tx, &ctx, contato.id, Some(depto.id), None, None)
        .await
        .unwrap();

    // 1. Criar Campo Personalizado
    let campo = campo_repo
        .criar(
            &mut tx,
            &ctx,
            "cpf_cliente",
            "CPF do Cliente",
            "GLOBAL",
            "texto",
            None,
        )
        .await
        .expect("Falha ao criar campo personalizado");
    assert_eq!(campo.slug, "cpf_cliente");

    let campos = campo_repo
        .listar_por_escopo(&mut tx, &ctx, "GLOBAL", None)
        .await
        .unwrap();
    assert!(!campos.is_empty());
    assert_eq!(campos[0].id, campo.id);

    // 2. Upsert Valor de Campo
    let valor_json = serde_json::json!("123.456.789-00");
    let valor = valor_repo
        .upsert(
            &mut tx,
            &ctx,
            atendimento.id,
            campo.id,
            valor_json.clone(),
            "bot",
            Some(0.99),
        )
        .await
        .expect("Falha ao salvar valor do campo");

    assert_eq!(valor.valor, valor_json);
    assert_eq!(valor.origem, "bot");

    // Listar valores por atendimento
    let valores = valor_repo
        .listar_por_atendimento(&mut tx, &ctx, atendimento.id)
        .await
        .unwrap();
    assert_eq!(valores.len(), 1);
    assert_eq!(valores[0].campo_id, campo.id);
    assert_eq!(valores[0].valor, valor_json);

    // 3. Criar e Aplicar Etiquetas
    let etiqueta = etiqueta_repo
        .criar(&mut tx, &ctx, "Urgente", Some("#FF0000"))
        .await
        .expect("Falha ao criar etiqueta");
    assert_eq!(etiqueta.nome, "Urgente");

    etiqueta_repo
        .aplicar(&mut tx, &ctx, atendimento.id, etiqueta.id)
        .await
        .expect("Falha ao aplicar etiqueta");

    let etiquetas_ativas = etiqueta_repo.listar_ativas(&mut tx, &ctx).await.unwrap();
    assert_eq!(etiquetas_ativas.len(), 1);
    assert_eq!(etiquetas_ativas[0].id, etiqueta.id);

    etiqueta_repo
        .remover(&mut tx, &ctx, atendimento.id, etiqueta.id)
        .await
        .expect("Falha ao remover etiqueta");

    // 4. Criar e Listar Notas
    let nota = nota_repo
        .criar(
            &mut tx,
            &ctx,
            atendimento.id,
            "Nota interna sobre o caso",
            None,
        )
        .await
        .expect("Falha ao criar nota");
    assert_eq!(nota.texto, "Nota interna sobre o caso");

    let notas = nota_repo
        .listar_por_atendimento(&mut tx, &ctx, atendimento.id)
        .await
        .unwrap();
    assert_eq!(notas.len(), 1);
    assert_eq!(notas[0].id, nota.id);

    tx.rollback().await.unwrap();
}

/// Prova o isolamento RLS do domínio de atendimentos: um atendimento criado no
/// Tenant A não pode ser lido (por id) nem listado (por status) sob o Tenant B.
/// Executa com a role de runtime (NOBYPASSRLS), então a policy fail-closed é exercida
/// de verdade — sem o filtro `tenant_id` explícito + RLS, Tenant B veria os dados.
#[tokio::test]
async fn test_atendimentos_rls_isolation() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let contato_repo = PostgresContatoRepository;
    let atendimento_repo = PostgresAtendimentoRepository;

    // 1. Tenant A cria contato + atendimento
    let tenant_a = criar_tenant_para_teste(&mut tx, "Tenant A Atend").await;
    configurar_tenant_transacao(&mut tx, tenant_a.id).await;
    let ctx_a = criar_contexto_teste(tenant_a.id);

    let contato_a = contato_repo
        .salvar(&mut tx, &ctx_a, "5511900001111", Some("Contato A"))
        .await
        .unwrap();
    let atendimento_a = atendimento_repo
        .criar(&mut tx, &ctx_a, contato_a.id, None, None, None)
        .await
        .unwrap();

    // 2. Tenant B tenta acessar o atendimento do Tenant A
    let tenant_b = criar_tenant_para_teste(&mut tx, "Tenant B Atend").await;
    configurar_tenant_transacao(&mut tx, tenant_b.id).await;
    let ctx_b = criar_contexto_teste(tenant_b.id);

    let busca_b = atendimento_repo
        .buscar_por_id(&mut tx, &ctx_b, atendimento_a.id)
        .await
        .unwrap();
    assert!(
        busca_b.is_none(),
        "Tenant B acessou atendimento do Tenant A por id!"
    );

    let lista_b = atendimento_repo
        .listar_por_status(&mut tx, &ctx_b, "fila", None, 100)
        .await
        .unwrap();
    assert!(
        lista_b.iter().all(|a| a.id != atendimento_a.id),
        "Tenant B listou atendimento do Tenant A por status!"
    );

    tx.rollback().await.unwrap();
}

/// RBAC fino por fluxo (WS-5a): `listar_por_status` só devolve atendimentos já
/// roteados a um fluxo Kanban quando o `RequestContext` tem `flow_permission` para
/// aquele fluxo; atendimentos sem fluxo atribuído (pré-roteamento) continuam visíveis.
#[tokio::test]
async fn test_listar_por_status_filtra_por_flow_permission() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let depto_repo = PostgresDepartamentoRepository;
    let fluxo_repo = PostgresFluxoAtendimentoRepository;
    let contato_repo = PostgresContatoRepository;
    let atendimento_repo = PostgresAtendimentoRepository;

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Flow Permission").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx_admin = criar_contexto_teste(tenant.id);

    let depto = depto_repo
        .criar(&mut tx, &ctx_admin, "Suporte Fluxo", None)
        .await
        .unwrap();
    let fluxo_permitido = fluxo_repo
        .criar(&mut tx, &ctx_admin, depto.id, "Fluxo Permitido", None)
        .await
        .unwrap();
    let fluxo_barrado = fluxo_repo
        .criar(&mut tx, &ctx_admin, depto.id, "Fluxo Barrado", None)
        .await
        .unwrap();

    let contato = contato_repo
        .salvar(&mut tx, &ctx_admin, "5511900002222", Some("Contato Fluxo"))
        .await
        .unwrap();

    let atendimento_fluxo_1 = atendimento_repo
        .criar(
            &mut tx,
            &ctx_admin,
            contato.id,
            None,
            Some(fluxo_permitido.id),
            None,
        )
        .await
        .unwrap();
    let atendimento_fluxo_99 = atendimento_repo
        .criar(
            &mut tx,
            &ctx_admin,
            contato.id,
            None,
            Some(fluxo_barrado.id),
            None,
        )
        .await
        .unwrap();
    let atendimento_sem_fluxo = atendimento_repo
        .criar(&mut tx, &ctx_admin, contato.id, None, None, None)
        .await
        .unwrap();

    // Atendente com flow_permission só para o fluxo permitido (sem bypass de admin).
    let ctx_atendente = RequestContext {
        tenant_id: tenant.id,
        user_id: 2,
        user_scopes: vec!["atendimentos:read".into()],
        flow_permissions: vec![fluxo_permitido.id],
    };

    let lista = atendimento_repo
        .listar_por_status(&mut tx, &ctx_atendente, "fila", None, 100)
        .await
        .unwrap();
    let ids: Vec<i32> = lista.iter().map(|a| a.id).collect();

    assert!(
        ids.contains(&atendimento_fluxo_1.id),
        "fluxo permitido deveria aparecer"
    );
    assert!(
        !ids.contains(&atendimento_fluxo_99.id),
        "fluxo sem permissão não deveria aparecer"
    );
    assert!(
        ids.contains(&atendimento_sem_fluxo.id),
        "atendimento sem fluxo atribuído deveria continuar visível"
    );

    tx.rollback().await.unwrap();
}

/// C3 — o atendimento que uma pessoa abre, não o que uma mensagem cria.
///
/// Três diferenças em relação ao que a ingestão cria, e cada uma existe por um
/// motivo que se paga na tela:
///
/// - **Nasce numa etapa.** A ingestão cria sem, e o fluxo é encaixado depois;
///   um atendimento sem etapa não aparece em coluna nenhuma do quadro. Para
///   algo que alguém acabou de abrir, nascer invisível é o pior desfecho.
/// - **`bot_pode_atender = false`.** Alguém decidiu falar com esse cliente; o
///   robô não entra no meio de uma conversa que uma pessoa começou.
/// - **`atendente_humano_id` = quem criou, quando quem criou atende.** A
///   coluna aponta para `oraculo_atendente`, e nem todo usuário do tenant é
///   atendente — um admin que abre a conversa não vira dono dela. Aqui o
///   usuário de teste não tem vínculo, então a conversa nasce na fila.
#[tokio::test]
async fn atendimento_iniciado_pelo_painel_nasce_visivel_e_sem_bot() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant C3").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &ctx, "Comercial", None)
        .await
        .unwrap();
    let fluxo = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &ctx, depto.id, "Prospecção", None)
        .await
        .unwrap();
    let etapa = PostgresEtapaFluxoRepository
        .criar(&mut tx, &ctx, fluxo.id, "Primeiro contato", 1, "fila", None)
        .await
        .unwrap();
    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511988887777", Some("Cliente Ativo"))
        .await
        .unwrap();

    let atendimento = PostgresAtendimentoRepository
        .criar_manual(
            &mut tx,
            &ctx,
            contato.id,
            fluxo.id,
            etapa.id,
            Some(depto.id),
            // Sem atendente vinculado: é o caso do admin que abre a conversa.
            None,
            Some("Renovação do contrato"),
        )
        .await
        .expect("atendimento manual criado");

    assert_eq!(
        atendimento.etapa_atual_id,
        Some(etapa.id),
        "nasceu sem etapa: não apareceria em coluna nenhuma do quadro"
    );

    // Contato de outra empresa ou excluído: recusado igual, sem criar conversa.
    let outro = criar_tenant_para_teste(&mut tx, "Tenant Manual Outro").await;
    configurar_tenant_transacao(&mut tx, outro.id).await;
    let ctx_outro = criar_contexto_teste(outro.id);
    let alheio = PostgresContatoRepository
        .salvar(&mut tx, &ctx_outro, "5511988886666", Some("Alheio"))
        .await
        .unwrap();
    configurar_tenant_transacao(&mut tx, ctx.tenant_id).await;
    let excluido = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511988885555", Some("Excluído"))
        .await
        .unwrap();
    sqlx::query("UPDATE oraculo_contato SET excluido_em = NOW() WHERE id = $1")
        .bind(excluido.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    for id in [alheio.id, excluido.id] {
        let r = PostgresAtendimentoRepository
            .criar_manual(&mut tx, &ctx, id, fluxo.id, etapa.id, None, None, None)
            .await;
        assert!(matches!(r, Err(infrastructure_postgres::DbError::NotFound)));
        let r =
            infrastructure_postgres::clientes::contato_numeros::travar_principal(&mut tx, &ctx, id)
                .await;
        assert!(matches!(r, Err(infrastructure_postgres::DbError::NotFound)));
    }
    assert!(
        !atendimento.bot_pode_atender,
        "a IA entraria numa conversa que uma pessoa começou"
    );
    assert_eq!(
        atendimento.atendente_humano_id, None,
        "sem vínculo de atendente a conversa tem de nascer na fila, não presa          a um id de `auth_user` que a FK aponta para outra tabela"
    );
    assert_eq!(
        atendimento.assunto.as_deref(),
        Some("Renovação do contrato")
    );

    tx.rollback().await.unwrap();
}

/// A invariante de um atendimento ativo por contato vale para o painel também.
///
/// É o que impede a fila de duplicar: dois cartões para o mesmo cliente fariam
/// dois operadores responderem sobre o mesmo assunto sem saber um do outro.
#[tokio::test]
async fn painel_nao_abre_segundo_atendimento_para_o_mesmo_contato() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant C3 dup").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let depto = PostgresDepartamentoRepository
        .criar(&mut tx, &ctx, "Comercial", None)
        .await
        .unwrap();
    let fluxo = PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &ctx, depto.id, "Prospecção", None)
        .await
        .unwrap();
    let etapa = PostgresEtapaFluxoRepository
        .criar(&mut tx, &ctx, fluxo.id, "Primeiro contato", 1, "fila", None)
        .await
        .unwrap();
    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511977776666", Some("Cliente Repetido"))
        .await
        .unwrap();

    let primeiro = PostgresAtendimentoRepository
        .criar_manual(
            &mut tx, &ctx, contato.id, fluxo.id, etapa.id, None, None, None,
        )
        .await
        .unwrap();

    // É o que o adaptador consulta antes de criar o segundo.
    let ativo = PostgresAtendimentoRepository
        .buscar_ativo_por_contato(&mut tx, &ctx, contato.id, Some("5511977776666"))
        .await
        .unwrap();

    assert_eq!(
        ativo.map(|a| a.id),
        Some(primeiro.id),
        "o painel criaria um segundo cartão para o mesmo cliente"
    );

    tx.rollback().await.unwrap();
}

/// Prepara um contato com um atendimento no status pedido, para os testes da
/// política de ticket da ingestão. `data_fim` recente imita o encerramento de
/// minutos atrás — o caso que a antiga reabertura de arquivado pegava.
async fn contato_com_atendimento_em(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ctx: &RequestContext,
    telefone: &str,
    status: &str,
) -> (i32, i32) {
    let contato = PostgresContatoRepository
        .salvar(tx, ctx, telefone, Some("Cliente Política"))
        .await
        .unwrap();
    let anterior = PostgresAtendimentoRepository
        .criar(tx, ctx, contato.id, None, None, None)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE oraculo_atendimento SET status = $2, \
         data_fim = CASE WHEN $2 = 'fila' THEN NULL ELSE NOW() - INTERVAL '1 hour' END \
         WHERE id = $1",
    )
    .bind(anterior.id)
    .bind(status)
    .execute(&mut **tx)
    .await
    .unwrap();
    (contato.id, anterior.id)
}

/// Contrato da ingestão: mensagem nova de contato com atendimento RESOLVIDO abre
/// atendimento novo; o resolvido não recebe mensagem nem muda de status.
#[tokio::test]
async fn mensagem_nova_em_resolvido_abre_atendimento_novo() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Politica Resolvido").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let telefone = "5511955554401";
    let (contato_id, anterior_id) =
        contato_com_atendimento_em(&mut tx, &ctx, telefone, "resolvido").await;

    let (atendimento, novo) =
        atendimento_para_mensagem_do_contato(&mut tx, &ctx, contato_id, telefone)
            .await
            .unwrap();
    assert!(novo, "resolvido não pode ser reaproveitado");
    assert_ne!(atendimento.id, anterior_id);
    assert_eq!(atendimento.status, "fila");

    let anterior = PostgresAtendimentoRepository
        .buscar_por_id(&mut tx, &ctx, anterior_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(anterior.status, "resolvido", "o encerrado fica encerrado");

    tx.rollback().await.unwrap();
}

/// Contrato da ingestão: ARQUIVADO há pouco também abre atendimento novo. A
/// reabertura antiga trocava só o status para `fila` e deixava o cartão na
/// coluna de finalização, recebendo mensagem como se estivesse resolvido.
#[tokio::test]
async fn mensagem_nova_em_arquivado_abre_atendimento_novo() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Politica Arquivado").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    for (i, status) in ["arquivado", "cancelado"].into_iter().enumerate() {
        let telefone = &format!("551195555441{i}");
        let (contato_id, anterior_id) =
            contato_com_atendimento_em(&mut tx, &ctx, telefone, status).await;

        let (atendimento, novo) =
            atendimento_para_mensagem_do_contato(&mut tx, &ctx, contato_id, telefone)
                .await
                .unwrap();
        assert!(novo, "{status} não pode ser reaberto pela mensagem nova");
        assert_ne!(atendimento.id, anterior_id);

        let anterior = PostgresAtendimentoRepository
            .buscar_por_id(&mut tx, &ctx, anterior_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(anterior.status, status, "o {status} fica como estava");
    }

    tx.rollback().await.unwrap();
}

/// Contrato da ingestão: atendimento ainda ATIVO (na fila) continua recebendo
/// as mensagens do contato — nada de segundo cartão.
#[tokio::test]
async fn mensagem_nova_em_fila_continua_no_mesmo_atendimento() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Politica Fila").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let telefone = "5511955554420";
    let (contato_id, anterior_id) =
        contato_com_atendimento_em(&mut tx, &ctx, telefone, "fila").await;

    let (atendimento, novo) =
        atendimento_para_mensagem_do_contato(&mut tx, &ctx, contato_id, telefone)
            .await
            .unwrap();
    assert!(!novo, "a fila é reaproveitada");
    assert_eq!(atendimento.id, anterior_id);

    tx.rollback().await.unwrap();
}

/// Contrato da ingestão: atendimento ativo mas excluído (soft delete) não é
/// reaproveitado — a mensagem nova abre outro, visível no quadro.
#[tokio::test]
async fn mensagem_nova_nao_cai_em_atendimento_excluido() {
    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Politica Excluido").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let telefone = "5511955554430";
    let (contato_id, anterior_id) =
        contato_com_atendimento_em(&mut tx, &ctx, telefone, "fila").await;
    sqlx::query("UPDATE oraculo_atendimento SET excluido_em = NOW() WHERE id = $1")
        .bind(anterior_id)
        .execute(&mut *tx)
        .await
        .unwrap();

    let (atendimento, novo) =
        atendimento_para_mensagem_do_contato(&mut tx, &ctx, contato_id, telefone)
            .await
            .unwrap();
    assert!(novo, "excluído não pode receber mensagem nova");
    assert_ne!(atendimento.id, anterior_id);

    tx.rollback().await.unwrap();
}

/// Exclusão definitiva (doc 39): some de todo lugar, não volta, libera o
/// telefone para um contato novo e fica visível só na lista de excluídos.
///
/// As consultas do módulo `exclusao` são montadas em texto a partir de uma lista
/// fechada de tipos (sem checagem do `sqlx prepare`), então é este teste que
/// prova que rodam no esquema migrado — inclusive os índices parciais da 0045.
#[tokio::test]
async fn test_exclusao_definitiva_de_contato_e_atendimento() {
    use infrastructure_postgres::atendimentos::atendimentos::listar_do_contato;
    use infrastructure_postgres::exclusao::{
        definir_ativo, descrever, excluir, listar_excluidos, ResultadoExclusao, TipoExcluivel,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let contato_repo = PostgresContatoRepository;
    let atendimento_repo = PostgresAtendimentoRepository;
    let depto_repo = PostgresDepartamentoRepository;

    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Exclusao Definitiva").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let contato = contato_repo
        .salvar(&mut tx, &ctx, "5511900007777", Some("Contato Excluido"))
        .await
        .unwrap();
    let conversa = atendimento_repo
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();

    // Desativar é reversível e o inativo continua na lista de gestão.
    assert_eq!(
        definir_ativo(
            &mut tx,
            &ctx,
            TipoExcluivel::Contato,
            contato.id as i64,
            false
        )
        .await
        .unwrap(),
        Some(true)
    );
    let lista = contato_repo
        .listar_por_tenant(&mut tx, &ctx, None, 50)
        .await
        .unwrap();
    assert!(lista.iter().any(|c| c.id == contato.id && !c.ativo));

    // A simulação mostra o nome a digitar e o que vai junto; nome errado não exclui.
    let d = descrever(&mut tx, &ctx, TipoExcluivel::Contato, contato.id as i64)
        .await
        .unwrap()
        .expect("contato existe");
    assert_eq!(d.rotulo, "Contato Excluido");
    assert_eq!(d.conversas, 1);
    assert_eq!(d.numeros, 1);
    assert_eq!(
        excluir(
            &mut tx,
            &ctx,
            TipoExcluivel::Contato,
            contato.id as i64,
            Some("Outro Nome")
        )
        .await
        .unwrap(),
        ResultadoExclusao::ConfirmacaoNaoConfere
    );

    // Excluir leva a conversa junto e tira os dois de todo lugar.
    let r = excluir(
        &mut tx,
        &ctx,
        TipoExcluivel::Contato,
        contato.id as i64,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        r,
        ResultadoExclusao::Excluido {
            cascata: vec![conversa.id as i64]
        }
    );
    let lista = contato_repo
        .listar_por_tenant(&mut tx, &ctx, None, 50)
        .await
        .unwrap();
    assert!(lista.iter().all(|c| c.id != contato.id));
    assert!(listar_do_contato(&mut tx, &ctx, contato.id, 50)
        .await
        .unwrap()
        .is_empty());
    let encerrada = atendimento_repo
        .buscar_por_id(&mut tx, &ctx, conversa.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(encerrada.status, "arquivado");

    // Não volta: nem reativar nem excluir de novo.
    assert_eq!(
        definir_ativo(
            &mut tx,
            &ctx,
            TipoExcluivel::Contato,
            contato.id as i64,
            true
        )
        .await
        .unwrap(),
        Some(false)
    );
    assert_eq!(
        excluir(
            &mut tx,
            &ctx,
            TipoExcluivel::Contato,
            contato.id as i64,
            None
        )
        .await
        .unwrap(),
        ResultadoExclusao::NaoEncontrado
    );

    // O telefone ficou livre: a mesma pessoa escrevendo de novo vira contato novo.
    assert!(contato_repo
        .buscar_por_telefone(&mut tx, &ctx, "5511900007777")
        .await
        .unwrap()
        .is_none());
    let novo = contato_repo
        .salvar(&mut tx, &ctx, "5511900007777", Some("Contato Novo"))
        .await
        .unwrap();
    assert_ne!(novo.id, contato.id);

    // Só a lista de excluídos mostra o que foi excluído.
    let excluidos = listar_excluidos(&mut tx, &ctx, None, 50).await.unwrap();
    assert!(excluidos
        .iter()
        .any(|i| i.tipo == "contato" && i.id == contato.id as i64));
    assert!(excluidos
        .iter()
        .any(|i| i.tipo == "atendimento" && i.id == conversa.id as i64));

    // Departamento com fluxo vivo não se exclui (decisão D3).
    let depto = depto_repo
        .criar(&mut tx, &ctx, "Setor Excluir", None)
        .await
        .unwrap();
    PostgresFluxoAtendimentoRepository
        .criar(&mut tx, &ctx, depto.id, "Fluxo Vivo", None)
        .await
        .unwrap();
    assert!(matches!(
        excluir(
            &mut tx,
            &ctx,
            TipoExcluivel::Departamento,
            depto.id as i64,
            None
        )
        .await
        .unwrap(),
        ResultadoExclusao::EmUso(_)
    ));

    tx.rollback().await.unwrap();
}

/// F5 — o ponteiro da imagem grava a chave da miniatura, a leitura da thread
/// a devolve e uma segunda gravação sem ela não a apaga.
#[tokio::test]
async fn test_miniatura_da_imagem_e_gravada_com_o_ponteiro() {
    use infrastructure_postgres::atendimentos::mensagens::AnexoMidia;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant F5 Miniatura").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511950000001", Some("Foto"))
        .await
        .unwrap();
    let conversa = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();
    let repo = PostgresMensagemRepository;
    let msg = repo
        .criar(
            &mut tx,
            &ctx,
            NovaMensagem::nova(conversa.id, "imagem", "", "5511950000001"),
        )
        .await
        .unwrap();

    repo.anexar_analise_midia(
        &mut tx,
        &ctx,
        msg.id,
        &AnexoMidia {
            arquivo_midia: Some("media/t/1/image/h".into()),
            mimetype_midia: Some("image/jpeg".into()),
            arquivo_miniatura: Some("media/t/1/image/h-miniatura".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // A análise chega depois, sem a miniatura: não pode apagá-la.
    repo.anexar_analise_midia(
        &mut tx,
        &ctx,
        msg.id,
        &AnexoMidia {
            analise_midia: Some("uma foto".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let thread = repo
        .listar_por_atendimento(&mut tx, &ctx, conversa.id, 50, 0)
        .await
        .unwrap();
    let gravada = thread.iter().find(|m| m.id == msg.id).unwrap();
    assert_eq!(
        gravada.arquivo_miniatura.as_deref(),
        Some("media/t/1/image/h-miniatura")
    );
    assert_eq!(gravada.analise_midia.as_deref(), Some("uma foto"));

    tx.rollback().await.unwrap();
}

/// A primeira carga do chat devolve as mensagens mais RECENTES, em ordem
/// crescente — e o cursor `before_id` segue para trás sem repetir nem pular.
///
/// Antes a consulta era `ORDER BY timestamp ASC LIMIT 50`: numa conversa longa a
/// tela mostrava o começo da conversa e escondia o que acabou de chegar.
#[tokio::test]
async fn test_primeira_carga_traz_as_mais_recentes_e_before_id_continua_para_tras() {
    use infrastructure_postgres::atendimentos::mensagens::listar_anteriores_a;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Mensagens Recentes").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511950000077", Some("Conversa longa"))
        .await
        .unwrap();
    let conversa = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();
    let repo = PostgresMensagemRepository;

    // 60 mensagens: mais que a janela padrão de 50. Dentro da transação o
    // `now()` é o mesmo para todas, então a ordem depende do desempate por id.
    let mut ids = Vec::new();
    for i in 0..60 {
        let texto = format!("mensagem {i}");
        let m = repo
            .criar(
                &mut tx,
                &ctx,
                NovaMensagem::nova(conversa.id, "texto", &texto, "5511950000077"),
            )
            .await
            .unwrap();
        ids.push(m.id);
    }

    // Primeira carga: as 50 últimas, em ordem crescente.
    let primeira = repo
        .listar_por_atendimento(&mut tx, &ctx, conversa.id, 50, 0)
        .await
        .unwrap();
    let ids_primeira: Vec<i32> = primeira.iter().map(|m| m.id).collect();
    assert_eq!(
        ids_primeira,
        ids[10..].to_vec(),
        "devia trazer as 50 mais recentes"
    );
    assert_eq!(
        primeira.last().map(|m| m.id),
        ids.last().copied(),
        "a mais recente tem de estar na tela"
    );

    // Rolagem para trás pelo cursor: as 10 que sobraram, sem repetir nenhuma
    // da primeira carga e sem pular nenhuma.
    let anteriores = listar_anteriores_a(&mut tx, &ctx, conversa.id, ids_primeira[0], 50)
        .await
        .unwrap();
    let ids_anteriores: Vec<i32> = anteriores.iter().map(|m| m.id).collect();
    assert_eq!(ids_anteriores, ids[..10].to_vec());

    // O caminho com offset (quem não usa cursor) conta a partir do fim: pular
    // as 50 mais recentes e pegar 10 devolve as 10 mais antigas, crescentes.
    let por_offset = repo
        .listar_por_atendimento(&mut tx, &ctx, conversa.id, 10, 50)
        .await
        .unwrap();
    let ids_offset: Vec<i32> = por_offset.iter().map(|m| m.id).collect();
    assert_eq!(ids_offset, ids[..10].to_vec());

    tx.rollback().await.unwrap();
}

/// Horário truncado em segundos: é a resolução do `messageTimestamp`, e evita
/// comparar nanossegundos do chrono com microssegundos do Postgres.
fn horas_atras(horas: i64) -> chrono::DateTime<chrono::Utc> {
    let t = chrono::Utc::now() - chrono::Duration::hours(horas);
    chrono::DateTime::from_timestamp(t.timestamp(), 0).unwrap()
}

/// A mensagem guarda o horário em que aconteceu no WhatsApp, e não o da
/// gravação. A reentrega tardia (mesmo stanzaId) devolve a linha gravada, com
/// o horário original — não ganha o horário de chegada.
#[tokio::test]
async fn test_mensagem_grava_o_horario_original_e_a_reentrega_nao_o_muda() {
    use infrastructure_postgres::atendimentos::mensagens::importar_conversa_do_historico;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Horario Original").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511950000101", Some("Horario"))
        .await
        .unwrap();
    let conversa = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();
    let repo = PostgresMensagemRepository;

    let antigo = horas_atras(72);
    let gravada = repo
        .criar(
            &mut tx,
            &ctx,
            NovaMensagem {
                message_id_whatsapp: Some("ts-original-1"),
                timestamp: Some(antigo),
                ..NovaMensagem::nova(conversa.id, "texto", "oi", "5511950000101")
            },
        )
        .await
        .unwrap();
    assert_eq!(
        gravada.timestamp, antigo,
        "o horário do WhatsApp foi descartado"
    );

    // Reentrega: o caminho de ingestão acha a linha pelo stanzaId e a devolve.
    let reentregue = repo
        .buscar_por_whatsapp_id(&mut tx, &ctx, "ts-original-1")
        .await
        .unwrap()
        .expect("a mensagem gravada");
    assert_eq!(reentregue.id, gravada.id);
    assert_eq!(reentregue.timestamp, antigo);

    // O mesmo stanzaId vindo pelo histórico do aparelho também não duplica
    // nem mexe no horário.
    let resumo = importar_conversa_do_historico(
        &mut tx,
        &ctx,
        "5511950000101",
        &[domain_whatsapp::historico::MensagemDoHistorico {
            message_id: "ts-original-1".into(),
            de_mim: false,
            timestamp_ms: chrono::Utc::now().timestamp_millis(),
            conteudo: "oi".into(),
        }],
    )
    .await
    .unwrap();
    assert_eq!((resumo.gravadas, resumo.duplicadas), (0, 1));
    let (linhas, horario): (i64, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        "SELECT COUNT(*), MAX(timestamp) FROM oraculo_mensagem \
         WHERE tenant_id = $1 AND message_id_whatsapp = 'ts-original-1'",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(linhas, 1);
    assert_eq!(horario, antigo);

    // Sem horário: vale o da gravação. Horário no futuro (relógio adiantado)
    // é limitado ao da gravação.
    let (agora,): (chrono::DateTime<chrono::Utc>,) = sqlx::query_as("SELECT now()")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let sem_horario = repo
        .criar(
            &mut tx,
            &ctx,
            NovaMensagem::nova(conversa.id, "texto", "sem", "atendente"),
        )
        .await
        .unwrap();
    assert_eq!(sem_horario.timestamp, agora);
    let futura = repo
        .criar(
            &mut tx,
            &ctx,
            NovaMensagem {
                timestamp: Some(chrono::Utc::now() + chrono::Duration::days(1)),
                ..NovaMensagem::nova(conversa.id, "texto", "futuro", "5511950000101")
            },
        )
        .await
        .unwrap();
    assert_eq!(futura.timestamp, agora);

    tx.rollback().await.unwrap();
}

/// A mensagem do contato grava o TELEFONE em `remetente`. O contador de não
/// lidas e o filtro "só não lidos" do quadro precisam contá-la; antes
/// comparavam com a palavra `contato` e ficavam sempre em zero.
#[tokio::test]
async fn test_nao_lidas_contam_a_mensagem_do_contato() {
    use infrastructure_postgres::atendimentos::atendimentos::{
        exportar_quadro, listar_ativos_do_tenant, FiltroDoQuadro,
    };

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Nao Lidas").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511950000102", Some("Nao lidas"))
        .await
        .unwrap();
    let conversa = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();
    let sem_pendencia_contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511950000103", Some("Respondido"))
        .await
        .unwrap();
    let respondida = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, sem_pendencia_contato.id, None, None, None)
        .await
        .unwrap();
    let repo = PostgresMensagemRepository;
    for (atendimento, texto, remetente) in [
        (conversa.id, "pergunta", "5511950000102"),
        (conversa.id, "resposta", "atendente"),
        (conversa.id, "da IA", "bot"),
        (respondida.id, "so saida", "atendente"),
    ] {
        repo.criar(
            &mut tx,
            &ctx,
            NovaMensagem::nova(atendimento, "texto", texto, remetente),
        )
        .await
        .unwrap();
    }

    let quadro = exportar_quadro(&mut tx, &ctx, None, &FiltroDoQuadro::default(), 100)
        .await
        .unwrap();
    let nao_lidas = |id: i32| quadro.iter().find(|l| l.id == id).map(|l| l.nao_lidas);
    assert_eq!(
        nao_lidas(conversa.id),
        Some(1),
        "só a mensagem do contato conta"
    );
    assert_eq!(nao_lidas(respondida.id), Some(0));

    let filtro = FiltroDoQuadro {
        somente_nao_lidos: true,
        ..Default::default()
    };
    let so_nao_lidos: Vec<i32> = listar_ativos_do_tenant(&mut tx, &ctx, None, &filtro, 100)
        .await
        .unwrap()
        .iter()
        .map(|a| a.id)
        .collect();
    assert!(so_nao_lidos.contains(&conversa.id));
    assert!(!so_nao_lidos.contains(&respondida.id));

    tx.rollback().await.unwrap();
}

/// Histórico do aparelho: cada mensagem vai para o atendimento do contato em
/// curso no horário dela, nasce lida (e entregue, se saiu do aparelho), e o
/// reenvio do mesmo histórico não duplica nada.
#[tokio::test]
async fn test_historico_entra_no_atendimento_da_epoca_e_nao_duplica() {
    use domain_whatsapp::historico::MensagemDoHistorico;
    use infrastructure_postgres::atendimentos::mensagens::importar_conversa_do_historico;

    let pool = obter_pool_teste().await;
    let mut tx = pool.begin().await.unwrap();
    let tenant = criar_tenant_para_teste(&mut tx, "Tenant Historico").await;
    configurar_tenant_transacao(&mut tx, tenant.id).await;
    let ctx = criar_contexto_teste(tenant.id);

    let contato = PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511950000104", Some("Historico"))
        .await
        .unwrap();
    let antigo = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();
    let atual = PostgresAtendimentoRepository
        .criar(&mut tx, &ctx, contato.id, None, None, None)
        .await
        .unwrap();
    for (id, horas) in [(antigo.id, 240), (atual.id, 48)] {
        sqlx::query(
            "UPDATE oraculo_atendimento SET data_inicio = $1 WHERE tenant_id = $2 AND id = $3",
        )
        .bind(horas_atras(horas))
        .bind(tenant.id)
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    }

    let mensagem = |id: &str, de_mim: bool, horas: i64| MensagemDoHistorico {
        message_id: id.into(),
        de_mim,
        timestamp_ms: horas_atras(horas).timestamp_millis(),
        conteudo: format!("texto {id}"),
    };
    let lote = vec![
        mensagem("H-ANTES-DE-TUDO", false, 480),
        mensagem("H-DO-ANTIGO", false, 120),
        mensagem("H-DO-ATUAL", true, 24),
    ];

    let primeiro = importar_conversa_do_historico(&mut tx, &ctx, "5511950000104", &lote)
        .await
        .unwrap();
    assert_eq!(primeiro.gravadas, 3);
    assert_eq!(primeiro.duplicadas, 0);

    let repo = PostgresMensagemRepository;
    let mut linhas = Vec::new();
    for id in ["H-ANTES-DE-TUDO", "H-DO-ANTIGO", "H-DO-ATUAL"] {
        linhas.push(
            repo.buscar_por_whatsapp_id(&mut tx, &ctx, id)
                .await
                .unwrap()
                .expect("mensagem do histórico gravada"),
        );
    }
    assert_eq!(
        linhas[0].atendimento_id, antigo.id,
        "anterior a todos: o primeiro"
    );
    assert_eq!(linhas[1].atendimento_id, antigo.id);
    assert_eq!(linhas[2].atendimento_id, atual.id);
    assert_eq!(linhas[0].remetente, "5511950000104");
    assert_eq!(
        linhas[0].timestamp.timestamp_millis(),
        lote[0].timestamp_ms,
        "o horário original do histórico"
    );
    assert!(linhas.iter().all(|m| m.lido), "histórico nasce lido");
    assert_eq!(linhas[2].remetente, "atendente");
    assert_eq!(
        linhas[2].status_envio, "sent",
        "saiu do aparelho: nunca reenviar"
    );

    // O mesmo histórico de novo (o WhatsApp reenvia lotes): nada duplica.
    let segundo = importar_conversa_do_historico(&mut tx, &ctx, "5511950000104", &lote)
        .await
        .unwrap();
    assert_eq!((segundo.gravadas, segundo.duplicadas), (0, 3));
    let (total,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM oraculo_mensagem WHERE tenant_id = $1 AND message_id_whatsapp LIKE 'H-%'",
    )
    .bind(tenant.id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(total, 3);

    // Telefone de ninguém: nada é criado.
    let estranho = importar_conversa_do_historico(
        &mut tx,
        &ctx,
        "5511950000199",
        &[mensagem("H-ESTRANHO", false, 1)],
    )
    .await
    .unwrap();
    assert_eq!(estranho.sem_contato, 1);
    assert_eq!(estranho.gravadas, 0);

    // Contato sem atendimento: também não cria conversa.
    PostgresContatoRepository
        .salvar(&mut tx, &ctx, "5511950000105", Some("Sem conversa"))
        .await
        .unwrap();
    let sem_conversa = importar_conversa_do_historico(
        &mut tx,
        &ctx,
        "5511950000105",
        &[mensagem("H-SEM-CONVERSA", false, 1)],
    )
    .await
    .unwrap();
    assert_eq!(sem_conversa.sem_atendimento, 1);

    tx.rollback().await.unwrap();
}
