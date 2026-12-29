//! Rajada de chamadas RPC contra um `data_postgres` no ar (workflow `carga.yml`).
//!
//! Uso: `carga <leitura|escrita> <quantas> <prefixo> [ok]`
//!
//! Toda chamada tem de voltar em até 4 s, com sucesso ou com erro que o cliente
//! pode repetir (`retryable`). Com `ok`, só o sucesso serve. Na escrita, a última
//! linha traz quantas gravações foram confirmadas, para conferir no banco.

use contracts::{Envelope, MessageKind};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TETO: Duration = Duration::from_secs(4);

fn envelope(metodo: &str, payload: serde_json::Value) -> Envelope {
    Envelope {
        tenant_id: uuid::Uuid::nil().to_string(),
        schema_version: 1,
        message_id: uuid::Uuid::now_v7().to_string(),
        causation_id: String::new(),
        traceparent: String::new(),
        occurred_at: chrono::Utc::now().timestamp_millis(),
        kind: MessageKind::Request as i32,
        method: metodo.to_string(),
        payload: payload.to_string().into_bytes(),
        error: None,
        auth_user_id: 1,
        auth_scopes: vec!["*".to_string()],
        auth_is_superuser: true,
        flow_permissions: vec![],
        user_agent: String::new(),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [modo, quantas, prefixo, resto @ ..] = args.as_slice() else {
        anyhow::bail!("uso: carga <leitura|escrita> <quantas> <prefixo> [ok]");
    };
    let quantas: usize = quantas.parse()?;
    let so_sucesso = resto.first().is_some_and(|r| r == "ok");
    let cliente = Arc::new(transport::runtime::conectar_cliente("data_postgres").await?);

    let mut tarefas = Vec::with_capacity(quantas);
    for i in 0..quantas {
        let cliente = cliente.clone();
        let env = if modo == "escrita" {
            envelope(
                "UpsertCoreSetting",
                serde_json::json!({ "key": format!("{prefixo}_{i}"), "value": "1" }),
            )
        } else {
            envelope("ListCoreSettings", serde_json::json!({}))
        };
        tarefas.push(tokio::spawn(async move {
            let inicio = Instant::now();
            // Prazo maior que o teto: a espera silenciosa tem de aparecer na medida.
            let resposta = cliente.call(env, Duration::from_secs(15)).await;
            (inicio.elapsed(), resposta)
        }));
    }

    let (mut confirmadas, mut problemas) = (0usize, 0usize);
    let mut resultados: BTreeMap<String, usize> = BTreeMap::new();
    let mut mais_lenta = Duration::ZERO;
    for tarefa in tarefas {
        let (tempo, resposta) = tarefa.await?;
        mais_lenta = mais_lenta.max(tempo);
        let (rotulo, aceito) = match resposta {
            Ok(r) => match r.error {
                None => {
                    confirmadas += 1;
                    ("ok".to_string(), true)
                }
                Some(e) => (
                    format!("{} repetivel={} {}", e.code, e.retryable, e.message),
                    e.retryable && !so_sucesso,
                ),
            },
            Err(e) => (format!("transporte: {e}"), false),
        };
        if !aceito || tempo > TETO {
            problemas += 1;
        }
        *resultados.entry(rotulo).or_default() += 1;
    }
    println!("{modo}: {quantas} chamadas, mais lenta {mais_lenta:?}, {problemas} fora do aceito");
    for (rotulo, n) in &resultados {
        println!("  {n} x {rotulo}");
    }
    println!("confirmadas={confirmadas}");
    if problemas > 0 {
        anyhow::bail!("{problemas} chamada(s) sem resposta aceitável em {TETO:?}");
    }
    Ok(())
}
