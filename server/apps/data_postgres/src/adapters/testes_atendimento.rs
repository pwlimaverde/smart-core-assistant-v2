//! O adapter do atendimento no banco real, com a role restrita: mídias da
//! conversa, devolução à fila, campos extraídos pela IA, roteamento pela conexão
//! e transferência com atribuição. Os handlers têm testes com dublê; aqui roda a
//! transação inteira.

use sqlx::PgPool;
use uuid::Uuid;

use infrastructure_postgres::atendimentos::atendimentos::{
    Atendimento, AtendimentoRepository, FiltroDoQuadro, PostgresAtendimentoRepository,
};
use infrastructure_postgres::atendimentos::campos::{
    CampoPersonalizadoRepository, NovoCampoPersonalizado, PostgresCampoPersonalizadoRepository,
    PostgresValorCampoRepository, ValorCampoRepository,
};
use infrastructure_postgres::atendimentos::mensagens::{
    AnexoMidia, MensagemRepository, NovaMensagem, PostgresMensagemRepository,
};
use infrastructure_postgres::clientes::contatos::{ContatoRepository, PostgresContatoRepository};
use infrastructure_postgres::integracoes::conexoes::definir_departamento;
use infrastructure_postgres::integracoes::whatsapp::{
    PostgresWhatsappInstanceRepository, WhatsappInstanceRepository,
};
use infrastructure_postgres::operacional::atendentes::{
    AtendenteRepository, PostgresAtendenteRepository,
};
use infrastructure_postgres::operacional::departamentos::{
    DepartamentoRepository, PostgresDepartamentoRepository,
};
use infrastructure_postgres::operacional::fluxos::{
    EtapaFluxoRepository, FluxoAtendimentoRepository, PostgresEtapaFluxoRepository,
    PostgresFluxoAtendimentoRepository,
};
use infrastructure_postgres::{CipherManager, RequestContext};

use super::PgAtendimentoStore;
use crate::ports::{AtendimentoStore, CampoExtraidoDto};

const TELEFONE: &str = "5511950004004";

struct Fluxo {
    departamento: i32,
    id: i32,
    entrada: i32,
    trabalho: i32,
}

struct Cenario {
    admin: PgPool,
    runtime: PgPool,
    store: PgAtendimentoStore,
    ctx: RequestContext,
    /// "Vendas" (o primeiro ativo do tenant) e "Suporte".
    fluxos: Vec<Fluxo>,
}

/// Roda `$corpo` numa transação do tenant e confirma.
macro_rules! no_tenant {
    ($c:expr, |$tx:ident| $corpo:block) => {{
        let mut $tx = $c.runtime.begin().await.expect("transação");
        sqlx::query("SELECT set_config('app.current_tenant', $1, true)")
            .bind($c.ctx.tenant_id.to_string())
            .execute(&mut *$tx)
            .await
            .expect("tenant da transação");
        let saida = $corpo;
        $tx.commit().await.expect("commit");
        saida
    }};
}

async fn cenario() -> Cenario {
    test_support::ensure_tunnel();
    let url = |nome: &str| std::env::var(nome).unwrap_or_else(|_| panic!("{nome} ausente"));
    let admin = PgPool::connect(&url("DATABASE_ADMIN_URL"))
        .await
        .expect("pool administrativo");
    infrastructure_postgres::inicializar_banco_dados(&admin)
        .await
        .expect("migrations");
    let runtime = PgPool::connect(&url("DATABASE_URL"))
        .await
        .expect("pool de runtime");
    sqlx::query(
        "INSERT INTO auth_user (id, username, email, is_active, is_staff, is_superuser) \
         VALUES (1, 'test_admin', 'test@test.com', true, false, false) \
         ON CONFLICT (id) DO NOTHING",
    )
    .execute(&admin)
    .await
    .expect("dono do tenant");
    let tenant_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO tenants_tenant (id, name, slug, api_key, owner_id, active) \
         VALUES ($1, 'Atendimento real', $2, $2, 1, TRUE)",
    )
    .bind(tenant_id)
    .bind(format!("atd-{tenant_id}"))
    .execute(&admin)
    .await
    .expect("tenant");

    let mut c = Cenario {
        store: PgAtendimentoStore::new(runtime.clone(), Some(admin.clone())),
        admin,
        runtime,
        ctx: RequestContext {
            tenant_id,
            user_id: 1,
            user_scopes: vec!["*".into()],
            flow_permissions: Vec::new(),
        },
        fluxos: Vec::new(),
    };
    for nome in ["Vendas", "Suporte"] {
        let fluxo = no_tenant!(c, |tx| {
            let departamento = PostgresDepartamentoRepository
                .criar(&mut tx, &c.ctx, nome, None)
                .await
                .unwrap()
                .id;
            let id = PostgresFluxoAtendimentoRepository
                .criar(&mut tx, &c.ctx, departamento, nome, None)
                .await
                .unwrap()
                .id;
            let etapas = PostgresEtapaFluxoRepository;
            let entrada = etapas
                .criar(&mut tx, &c.ctx, id, "Entrada", 1, "fila", None)
                .await
                .unwrap()
                .id;
            let trabalho = etapas
                .criar(&mut tx, &c.ctx, id, "Atendendo", 2, "trabalho", None)
                .await
                .unwrap()
                .id;
            Fluxo {
                departamento,
                id,
                entrada,
                trabalho,
            }
        });
        c.fluxos.push(fluxo);
    }
    c
}

impl Cenario {
    async fn conversa(&self, telefone: &str) -> i32 {
        no_tenant!(self, |tx| {
            let contato = PostgresContatoRepository
                .salvar(&mut tx, &self.ctx, telefone, Some("Cliente"))
                .await
                .unwrap()
                .id;
            PostgresAtendimentoRepository
                .criar(&mut tx, &self.ctx, contato, None, None, None)
                .await
                .unwrap()
                .id
        })
    }

    async fn mensagem(&self, atendimento: i32, texto: &str) -> i32 {
        no_tenant!(self, |tx| {
            PostgresMensagemRepository
                .criar(
                    &mut tx,
                    &self.ctx,
                    NovaMensagem::nova(atendimento, "texto", texto, TELEFONE),
                )
                .await
                .unwrap()
                .id
        })
    }

    async fn atendente(&self, nome: &str, fluxo: i32) -> i32 {
        no_tenant!(self, |tx| {
            PostgresAtendenteRepository
                .criar(
                    &mut tx,
                    &self.ctx,
                    nome,
                    &format!("{nome}@exemplo.com"),
                    "Equipe",
                    fluxo,
                    None,
                )
                .await
                .unwrap()
                .id
        })
    }

    async fn ler(&self, atendimento: i32) -> Atendimento {
        no_tenant!(self, |tx| {
            PostgresAtendimentoRepository
                .buscar_por_id(&mut tx, &self.ctx, atendimento)
                .await
                .unwrap()
                .expect("atendimento")
        })
    }

    async fn limpar(self) {
        // O tenant sai pela cascata; o atendente vai antes porque segura o fluxo.
        for sql in [
            "DELETE FROM oraculo_atendente WHERE tenant_id = $1",
            "DELETE FROM tenants_tenant WHERE id = $1",
        ] {
            sqlx::query(sql)
                .bind(self.ctx.tenant_id)
                .execute(&self.admin)
                .await
                .expect("limpeza");
        }
    }
}

#[tokio::test]
async fn midias_da_conversa_sem_a_purgada_e_da_mais_nova_para_a_antiga() {
    let c = cenario().await;
    let conversa = c.conversa(TELEFONE).await;
    let outra = c.conversa("5511950004005").await;
    let mut ids = Vec::new();
    for (atendimento, texto) in [
        (conversa, "antiga"),
        (conversa, "nova"),
        (conversa, "purgada"),
        (outra, "de outra conversa"),
    ] {
        let id = c.mensagem(atendimento, texto).await;
        c.store
            .anexar_analise_midia(
                &c.ctx,
                id,
                AnexoMidia {
                    arquivo_midia: Some(format!("teste/{id}.jpg")),
                    mimetype_midia: Some("image/jpeg".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        ids.push(id);
    }
    c.mensagem(conversa, "só texto").await;
    c.store.marcar_midia_purgada(&c.ctx, ids[2]).await.unwrap();

    let achadas = c
        .store
        .listar_midias(&c.ctx, conversa, 10, 0)
        .await
        .unwrap();
    assert_eq!(
        achadas.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![ids[1], ids[0]]
    );
    let segunda_pagina = c.store.listar_midias(&c.ctx, conversa, 1, 1).await.unwrap();
    assert_eq!(segunda_pagina.len(), 1);
    assert_eq!(segunda_pagina[0].id, ids[0]);

    c.limpar().await;
}

#[tokio::test]
async fn atribuir_nao_rouba_e_soltar_devolve_o_cartao_a_entrada() {
    let c = cenario().await;
    let vendas = &c.fluxos[0];
    let conversa = c.conversa(TELEFONE).await;
    let primeira = c.atendente("primeira", vendas.id).await;
    let segunda = c.atendente("segunda", vendas.id).await;
    c.store
        .aplicar_politica_ticket_kanban(&c.ctx, conversa, 0)
        .await
        .unwrap();

    assert!(c
        .store
        .atribuir_atendimento(&c.ctx, conversa, Some(primeira))
        .await
        .unwrap());
    assert!(!c
        .store
        .atribuir_atendimento(&c.ctx, conversa, Some(segunda))
        .await
        .unwrap());
    assert_eq!(
        c.ler(conversa).await.atendente_humano_id,
        Some(primeira),
        "a conversa continua com quem a pegou"
    );

    no_tenant!(c, |tx| {
        let repo = PostgresAtendimentoRepository;
        repo.atualizar_etapa(&mut tx, &c.ctx, conversa, vendas.trabalho, None)
            .await
            .unwrap();
        repo.atualizar_status(&mut tx, &c.ctx, conversa, "em_atendimento")
            .await
            .unwrap();
    });
    assert!(c
        .store
        .atribuir_atendimento(&c.ctx, conversa, None)
        .await
        .unwrap());
    let solta = c.ler(conversa).await;
    assert_eq!(solta.atendente_humano_id, None);
    assert_eq!(solta.status, "fila");
    assert_eq!(solta.etapa_atual_id, Some(vendas.entrada));
    let eventos = c.store.listar_timeline(&c.ctx, conversa).await.unwrap();
    assert!(eventos
        .iter()
        .any(|e| e.descricao == "Atendendo → Entrada (devolvido à fila)"));

    // O status no pedido não desliga os outros filtros da lista.
    let com_dono = FiltroDoQuadro {
        atendente_id: Some(primeira),
        ..Default::default()
    };
    assert!(c
        .store
        .listar_atendimentos(&c.ctx, "fila", None, com_dono, 50)
        .await
        .unwrap()
        .is_empty());

    c.limpar().await;
}

#[tokio::test]
async fn campos_da_ia_respeitam_gente_o_apagado_e_o_nao_extraivel() {
    let c = cenario().await;
    let conversa = c.conversa(TELEFONE).await;
    let mut campos = Vec::new();
    for (slug, extrair) in [
        ("cidade", true),
        ("de-gente", true),
        ("apagado", true),
        ("interno", false),
    ] {
        campos.push(no_tenant!(c, |tx| {
            PostgresCampoPersonalizadoRepository
                .criar_completo(
                    &mut tx,
                    &c.ctx,
                    NovoCampoPersonalizado {
                        slug,
                        nome: slug,
                        descricao: "",
                        escopo: "GLOBAL",
                        fluxo_id: None,
                        tipo: "texto",
                        opcoes: serde_json::json!([]),
                        obrigatorio: false,
                        extrair_automaticamente: extrair,
                        extrair_hint: "",
                        mostrar_no_card: false,
                        ordem: 1,
                    },
                )
                .await
                .unwrap()
                .id
        }));
    }
    no_tenant!(c, |tx| {
        for (campo, valor) in [
            (campos[1], serde_json::json!("Recife")),
            (campos[2], serde_json::Value::Null),
        ] {
            PostgresValorCampoRepository
                .upsert(&mut tx, &c.ctx, conversa, campo, valor, "MANUAL", None)
                .await
                .unwrap();
        }
    });
    let mensagem = c.mensagem(conversa, "moro em Fortaleza").await;
    let extraido = |slug: &str, frase: &str, confianca: f64| CampoExtraidoDto {
        slug: slug.into(),
        valor_json: "\"Fortaleza\"".into(),
        confianca,
        frase_origem: frase.into(),
    };
    let frase = "moro em Fortaleza";

    let resumo = c
        .store
        .gravar_campos_extraidos(
            &c.ctx,
            conversa,
            vec![
                extraido("cidade", frase, 0.3),
                extraido("cidade", "vivo em Fortaleza", 0.9),
                extraido("cidade", frase, 0.9),
                extraido("de-gente", frase, 0.9),
                extraido("apagado", frase, 0.9),
                extraido("interno", frase, 0.9),
                extraido("inventado", frase, 0.9),
            ],
            Some(mensagem),
            vec![mensagem],
            0.7,
        )
        .await
        .unwrap();
    assert_eq!(resumo.recebidos, 7);
    assert_eq!(resumo.gravados, 1);
    assert_eq!(resumo.abaixo_do_piso, 1);
    assert_eq!(resumo.sem_frase_de_origem, 1);
    assert_eq!(resumo.humano_no_caminho, 2);
    assert_eq!(resumo.extracao_desligada, 1);
    assert_eq!(resumo.slug_desconhecido, 1);

    let valores = no_tenant!(c, |tx| {
        PostgresValorCampoRepository
            .listar_por_atendimento(&mut tx, &c.ctx, conversa)
            .await
            .unwrap()
    });
    let de = |campo: i64| valores.iter().find(|v| v.campo_id == campo);
    let cidade = de(campos[0]).expect("cidade gravada");
    assert_eq!(cidade.valor, serde_json::json!("Fortaleza"));
    assert_eq!(cidade.mensagem_origem_id, Some(mensagem));
    assert_eq!(de(campos[1]).unwrap().valor, serde_json::json!("Recife"));
    assert_eq!(de(campos[2]).unwrap().valor, serde_json::Value::Null);
    assert!(de(campos[3]).is_none());

    c.limpar().await;
}

#[tokio::test]
async fn conversa_nova_entra_no_fluxo_do_departamento_da_conexao() {
    let c = cenario().await;
    let suporte = &c.fluxos[1];
    let cipher = CipherManager::new_from_env().unwrap();
    let conexao = no_tenant!(c, |tx| {
        let id = PostgresWhatsappInstanceRepository
            .criar(&mut tx, &c.ctx, &cipher, "assistencia", "k", "evolution")
            .await
            .unwrap()
            .id;
        definir_departamento(&mut tx, &c.ctx, id, Some(suporte.departamento))
            .await
            .unwrap();
        id
    });

    let pela_conexao = c.conversa(TELEFONE).await;
    let r = c
        .store
        .aplicar_politica_ticket_kanban(&c.ctx, pela_conexao, conexao)
        .await
        .unwrap();
    assert!(r.moved);
    assert_eq!(r.fluxo_id, Some(suporte.id));
    let lido = c.ler(pela_conexao).await;
    assert_eq!(lido.departamento_id, Some(suporte.departamento));
    assert_eq!(lido.etapa_atual_id, Some(suporte.entrada));

    // A mensagem seguinte por outro número não rerroteia a conversa.
    let repetida = c
        .store
        .aplicar_politica_ticket_kanban(&c.ctx, pela_conexao, 0)
        .await
        .unwrap();
    assert!(!repetida.moved);
    assert_eq!(repetida.reason.as_deref(), Some("ja_posicionado"));
    assert_eq!(repetida.fluxo_id, Some(suporte.id));

    // Conexão sem departamento cai no primeiro fluxo ativo do tenant.
    let sem_rota = c.conversa("5511950004006").await;
    let r = c
        .store
        .aplicar_politica_ticket_kanban(&c.ctx, sem_rota, 0)
        .await
        .unwrap();
    assert_eq!(r.fluxo_id, Some(c.fluxos[0].id));

    c.limpar().await;
}

#[tokio::test]
async fn transferencia_entrega_a_quem_esta_no_fluxo_e_nao_troca_de_dono() {
    let c = cenario().await;
    let (vendas, suporte) = (&c.fluxos[0], &c.fluxos[1]);
    c.atendente("vendedora", vendas.id).await;

    // Ninguém no destino: transfere e fica na fila.
    let sozinha = c.conversa(TELEFONE).await;
    let r = c
        .store
        .transferir_atendimento_para_fluxo(&c.ctx, sozinha, suporte.id)
        .await
        .unwrap();
    assert!(r.transferido);
    assert_eq!(r.atendente_id, None);
    let lida = c.ler(sozinha).await;
    assert_eq!(lida.fluxo_atendimento_id, Some(suporte.id));
    assert_eq!(lida.etapa_atual_id, Some(suporte.entrada));

    // Com gente no destino, a conversa sai com dono, e o rodízio alterna.
    let ana = c.atendente("ana", suporte.id).await;
    let bia = c.atendente("bia", suporte.id).await;
    let mut donos = Vec::new();
    for telefone in ["5511950004007", "5511950004008"] {
        let conversa = c.conversa(telefone).await;
        let r = c
            .store
            .transferir_atendimento_para_fluxo(&c.ctx, conversa, suporte.id)
            .await
            .unwrap();
        assert_eq!(c.ler(conversa).await.atendente_humano_id, r.atendente_id);
        donos.push(r.atendente_id.expect("havia gente no fluxo"));
    }
    donos.sort_unstable();
    assert_eq!(donos, [ana, bia], "uma conversa para cada");

    // Conversa que já tem dono muda de fluxo sem trocar de mão.
    let com_dono = c.conversa("5511950004009").await;
    assert!(c
        .store
        .atribuir_atendimento(&c.ctx, com_dono, Some(ana))
        .await
        .unwrap());
    let r = c
        .store
        .transferir_atendimento_para_fluxo(&c.ctx, com_dono, vendas.id)
        .await
        .unwrap();
    assert!(r.transferido);
    assert_eq!(r.atendente_id, None);
    assert_eq!(c.ler(com_dono).await.atendente_humano_id, Some(ana));

    let r = c
        .store
        .transferir_atendimento_para_fluxo(&c.ctx, com_dono, i32::MAX)
        .await
        .unwrap();
    assert!(!r.transferido);
    assert_eq!(r.reason.as_deref(), Some("fluxo_inexistente"));

    c.limpar().await;
}
