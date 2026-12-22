//! A regra de atualização da importação (tabela B-D3 do plano 44).
//!
//! Vale para o arquivo e para a agenda do WhatsApp. Cada item é classificado
//! na ordem abaixo, e vale a primeira linha que casar:
//!
//! | # | Caso (o cartão, com os números que sobraram) | Ação |
//! |---|---|---|
//! | 1 | Sem telefone válido | não entra (contado pela leitura) |
//! | 2 | Números repetidos no próprio lote | ficam na primeira ocorrência |
//! | 3 | Todos os números na lista branca | nada muda |
//! | 4 | Números de dois ou mais contatos vivos | nada muda ("a revisar") |
//! | 5 | Números de um contato vivo | entram nele os que faltam; o nome só muda se o principal estiver no cartão e a fonte trouxer outro (histórico) |
//! | 6 | Só números de contato excluído | não recria ("excluído antes") |
//! | 7 | Nenhum número conhecido | cria um contato com todos |
//! | 8 | Contato que sumiu da fonte | nada muda (não é visto aqui) |
//!
//! Dentro de um cartão que entra, ficam de fora, contados: o número ignorado, o
//! de contato excluído e o que passa do teto por contato.
//!
//! O teto conta **alterações** (contatos novos, nomes e números acrescentados),
//! na ordem do telefone canônico, e nunca corta um cartão ao meio: o que passa
//! do teto fica para o próximo clique (B-D7).

use std::collections::{BTreeSet, HashMap, HashSet};

use domain_whatsapp::telefone::variantes;
use serde::Serialize;

use crate::item::{arrumar_nome, ItemDeAgenda, NumeroDeAgenda};
use crate::numero::TETO_NUMEROS;

/// Um contato vivo (ativo ou inativo, não excluído) do tenant que casa com
/// algum número do lote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContatoVivo {
    pub id: i32,
    /// Um dos números do contato: há um item por número que casou.
    pub telefone: String,
    /// Só o número principal renomeia (D19 do plano 47): a agenda costuma ter
    /// "Ana" e "Ana Trabalho".
    pub principal: bool,
    pub nome: Option<String>,
    /// Ligado a algum cliente (`oraculo_cliente_contatos`).
    pub vinculado_a_cliente: bool,
    /// Este número está na lista branca (os outros do contato não contam).
    pub na_lista_branca: bool,
    /// Quantos números o contato tem ao todo, para o teto por contato.
    pub total_de_numeros: i64,
}

/// O que o banco já tem para os números do lote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Base {
    pub vivos: Vec<ContatoVivo>,
    /// Telefones de contatos excluídos.
    pub telefones_excluidos: Vec<String>,
    /// Telefones das entradas valendo da lista branca.
    pub telefones_na_lista: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opcoes {
    /// B-D3a — não renomear contato ligado a cliente.
    pub nao_renomear_de_clientes: bool,
    /// Teto de alterações aplicadas neste lote.
    pub teto: usize,
}

/// As contagens da prévia e do lote (campo a campo como
/// `ContagensDeImportacao` do contrato). Os campos da leitura do arquivo
/// (`sem_telefone`, `duplicados`) e da agenda (`so_nome_de_perfil`,
/// `grupos_e_outros`) são somados por quem leu a fonte.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Contagens {
    pub novos: i64,
    pub nomes_a_atualizar: i64,
    pub sem_alteracao: i64,
    pub excluidos_antes: i64,
    pub na_lista_branca: i64,
    pub sem_telefone: i64,
    pub duplicados: i64,
    /// Contatos ligados a cliente com outro nome na fonte (renomeados, ou
    /// protegidos pela opção B-D3a).
    pub nomes_de_clientes_a_atualizar: i64,
    pub so_nome_de_perfil: i64,
    pub grupos_e_outros: i64,
    /// Alterações que passam do teto e ficam para o próximo clique.
    pub acima_do_teto: i64,
    /// Números novos em contatos que já existem.
    pub numeros_a_acrescentar: i64,
    /// Cartões com números de dois ou mais contatos: nada é gravado.
    pub a_revisar: i64,
    /// Números deixados de fora de um cartão que entrou.
    pub numeros_ignorados: i64,
    pub numeros_de_excluidos: i64,
    pub numeros_alem_do_limite: i64,
}

impl Contagens {
    /// Soma as contagens que só quem leu a fonte conhece: sem telefone e
    /// duplicados (arquivo), só nome de perfil e grupos (agenda).
    pub fn somar_da_fonte(&mut self, fonte: &Contagens) {
        self.sem_telefone += fonte.sem_telefone;
        self.duplicados += fonte.duplicados;
        self.so_nome_de_perfil += fonte.so_nome_de_perfil;
        self.grupos_e_outros += fonte.grupos_e_outros;
    }

    /// O que a confirmação vai aplicar: contatos novos, nomes e números
    /// acrescentados, dentro do teto. É
    /// o número que a tela mostra no botão e manda de volta como `esperado`.
    pub fn a_aplicar(&self) -> i64 {
        self.novos + self.nomes_a_atualizar + self.numeros_a_acrescentar - self.acima_do_teto
    }
}

/// Um nome a trocar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renomeacao {
    pub contato_id: i32,
    pub nome_anterior: Option<String>,
    pub nome_novo: String,
}

/// Números a acrescentar num contato que já existe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acrescimo {
    pub contato_id: i32,
    pub numeros: Vec<NumeroDeAgenda>,
}

/// O que aplicar e as contagens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plano {
    /// Contatos a criar; o primeiro número de cada um é o principal.
    pub criar: Vec<ItemDeAgenda>,
    pub renomear: Vec<Renomeacao>,
    pub acrescentar: Vec<Acrescimo>,
    /// Os contatos que cada cartão "a revisar" junta, em ordem de id.
    pub a_revisar: Vec<Vec<i32>>,
    pub contagens: Contagens,
}

/// A posição do número que será o principal de um contato novo: o preferido da
/// fonte, senão o primeiro celular, senão o primeiro. Número longo demais para
/// ser telefone (pode ser um identificador do WhatsApp) só vale se não houver
/// outro.
fn posicao_do_principal(numeros: &[NumeroDeAgenda]) -> usize {
    let e_telefone = |n: &NumeroDeAgenda| n.telefone.len() < 14;
    numeros
        .iter()
        .position(|n| n.preferido && e_telefone(n))
        .or_else(|| {
            numeros
                .iter()
                .position(|n| n.rotulo == "celular" && e_telefone(n))
        })
        .or_else(|| numeros.iter().position(e_telefone))
        .unwrap_or(0)
}

/// Classifica os itens contra a base, pela tabela do cabeçalho.
pub fn classificar(itens: &[ItemDeAgenda], base: &Base, opcoes: &Opcoes) -> Plano {
    // Contato vivo por forma do telefone; a forma exata gravada tem
    // prioridade sobre a variante (dado legado pode ter as duas linhas).
    let mut vivos: HashMap<String, &ContatoVivo> = HashMap::new();
    for c in &base.vivos {
        vivos.insert(c.telefone.clone(), c);
    }
    for c in &base.vivos {
        for forma in variantes(&c.telefone) {
            vivos.entry(forma).or_insert(c);
        }
    }
    let todas_as_formas = |telefones: &[String]| -> HashSet<String> {
        telefones.iter().flat_map(|t| variantes(t)).collect()
    };
    let excluidos = todas_as_formas(&base.telefones_excluidos);
    let na_lista = todas_as_formas(&base.telefones_na_lista);
    let vivo_de = |telefone: &str| {
        variantes(telefone)
            .iter()
            .find_map(|f| vivos.get(f).copied())
    };
    let ignorado = |telefone: &str| {
        vivo_de(telefone).is_some_and(|v| v.na_lista_branca)
            || variantes(telefone).iter().any(|f| na_lista.contains(f))
    };
    let excluido = |telefone: &str| variantes(telefone).iter().any(|f| excluidos.contains(f));

    // Ordem do menor telefone canônico do cartão: o teto corta sempre no mesmo
    // ponto, e o clique seguinte só encontra o restante.
    let mut ordenados: Vec<&ItemDeAgenda> = itens.iter().collect();
    ordenados.sort_by_key(|i| i.numeros.iter().map(|n| n.telefone.as_str()).min());

    let teto_de_numeros = usize::try_from(TETO_NUMEROS).unwrap_or(usize::MAX);
    let contar = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    let mut plano = Plano::default();
    let mut vistos: HashSet<String> = HashSet::new();
    // Números que o lote já pôs em cada contato existente.
    let mut acrescidos: HashMap<i32, usize> = HashMap::new();
    let mut aplicadas = 0usize;
    for item in ordenados {
        // 2. Repetidos no lote.
        let mut numeros: Vec<NumeroDeAgenda> = Vec::with_capacity(item.numeros.len());
        for n in &item.numeros {
            let formas = variantes(&n.telefone);
            if formas.iter().any(|f| vistos.contains(f)) {
                plano.contagens.duplicados += 1;
                continue;
            }
            vistos.extend(formas);
            numeros.push(n.clone());
        }
        if numeros.is_empty() {
            continue;
        }
        // 3. Todos ignorados.
        if numeros.iter().all(|n| ignorado(&n.telefone)) {
            plano.contagens.na_lista_branca += 1;
            continue;
        }
        // 4. De dois ou mais contatos. Um número ignorado também diz de quem é.
        let donos: BTreeSet<i32> = numeros
            .iter()
            .filter_map(|n| vivo_de(&n.telefone).map(|v| v.id))
            .collect();
        if donos.len() > 1 {
            plano.contagens.a_revisar += 1;
            plano.a_revisar.push(donos.into_iter().collect());
            continue;
        }

        let nome = arrumar_nome(&item.nome);
        let conhecidos: Vec<&ContatoVivo> = numeros
            .iter()
            .filter_map(|n| vivo_de(&n.telefone))
            .collect();
        let desconhecidos = numeros.iter().filter(|n| vivo_de(&n.telefone).is_none());
        let mut entram: Vec<NumeroDeAgenda> = Vec::new();
        let (mut ignorados, mut de_excluidos) = (0i64, 0i64);
        for n in desconhecidos {
            if ignorado(&n.telefone) {
                ignorados += 1;
            } else if excluido(&n.telefone) {
                de_excluidos += 1;
            } else {
                entram.push(n.clone());
            }
        }

        let Some(dono) = conhecidos.first().copied() else {
            // 6. Só existe excluído.
            if entram.is_empty() {
                plano.contagens.excluidos_antes += 1;
                continue;
            }
            // 7. Novo, com o principal na frente.
            let principal = entram.remove(posicao_do_principal(&entram));
            entram.insert(0, principal);
            let alem = entram.len().saturating_sub(teto_de_numeros);
            entram.truncate(teto_de_numeros);
            plano.contagens.numeros_ignorados += ignorados;
            plano.contagens.numeros_de_excluidos += de_excluidos;
            plano.contagens.numeros_alem_do_limite += contar(alem);
            plano.contagens.novos += 1;
            if aplicadas < opcoes.teto {
                aplicadas += 1;
                plano.criar.push(ItemDeAgenda {
                    nome,
                    numeros: entram,
                });
            } else {
                plano.contagens.acima_do_teto += 1;
            }
            continue;
        };

        // 5. De um contato só.
        plano.contagens.numeros_ignorados += ignorados;
        plano.contagens.numeros_de_excluidos += de_excluidos;
        let ja_tem = usize::try_from(dono.total_de_numeros).unwrap_or(0)
            + acrescidos.get(&dono.id).copied().unwrap_or(0);
        let cabem = teto_de_numeros.saturating_sub(ja_tem);
        plano.contagens.numeros_alem_do_limite += contar(entram.len().saturating_sub(cabem));
        entram.truncate(cabem);

        let atual = arrumar_nome(dono.nome.as_deref().unwrap_or(""));
        let outro_nome = !nome.is_empty()
            && nome != atual
            && conhecidos.iter().any(|v| v.principal && !v.na_lista_branca);
        let protegido = dono.vinculado_a_cliente && opcoes.nao_renomear_de_clientes;
        if outro_nome && dono.vinculado_a_cliente {
            plano.contagens.nomes_de_clientes_a_atualizar += 1;
        }
        let renomeia = outro_nome && !protegido;
        let custo = usize::from(renomeia) + entram.len();
        if custo == 0 {
            if !outro_nome {
                plano.contagens.sem_alteracao += 1;
            }
            continue;
        }
        plano.contagens.nomes_a_atualizar += i64::from(renomeia);
        plano.contagens.numeros_a_acrescentar += contar(entram.len());
        if aplicadas + custo > opcoes.teto {
            plano.contagens.acima_do_teto += contar(custo);
            continue;
        }
        aplicadas += custo;
        if renomeia {
            plano.renomear.push(Renomeacao {
                contato_id: dono.id,
                nome_anterior: dono.nome.clone(),
                nome_novo: nome,
            });
        }
        if !entram.is_empty() {
            *acrescidos.entry(dono.id).or_default() += entram.len();
            plano.acrescentar.push(Acrescimo {
                contato_id: dono.id,
                numeros: entram,
            });
        }
    }
    plano
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(telefone: &str, nome: &str) -> ItemDeAgenda {
        ItemDeAgenda::de_um_numero(telefone.into(), nome.into())
    }

    /// Cartão com vários números: `(telefone, rótulo, preferido)`.
    fn cartao(nome: &str, numeros: &[(&str, &'static str, bool)]) -> ItemDeAgenda {
        ItemDeAgenda {
            nome: nome.into(),
            numeros: numeros
                .iter()
                .map(|(telefone, rotulo, preferido)| NumeroDeAgenda {
                    telefone: telefone.to_string(),
                    rotulo,
                    preferido: *preferido,
                })
                .collect(),
        }
    }

    fn vivo(id: i32, telefone: &str, nome: &str) -> ContatoVivo {
        ContatoVivo {
            id,
            telefone: telefone.into(),
            principal: true,
            nome: (!nome.is_empty()).then(|| nome.to_string()),
            vinculado_a_cliente: false,
            na_lista_branca: false,
            total_de_numeros: 1,
        }
    }

    const SEM_TETO: Opcoes = Opcoes {
        nao_renomear_de_clientes: false,
        teto: 5_000,
    };

    #[test]
    fn linha_2_repetido_no_lote() {
        let p = classificar(
            &[item("5511987650001", "Ana"), item("551187650001", "Ana 2")],
            &Base::default(),
            &SEM_TETO,
        );
        assert_eq!(p.contagens.duplicados, 1);
        assert_eq!(p.criar.len(), 1);
    }

    #[test]
    fn linha_3_lista_branca_por_contato_e_por_numero() {
        let mut na_lista = vivo(1, "5511987650002", "Bia");
        na_lista.na_lista_branca = true;
        let base = Base {
            vivos: vec![na_lista],
            telefones_na_lista: vec!["551187650003".into()],
            ..Default::default()
        };
        let p = classificar(
            &[
                item("5511987650002", "Outro"),
                item("5511987650003", "Caio"),
            ],
            &base,
            &SEM_TETO,
        );
        assert_eq!(p.contagens.na_lista_branca, 2);
        assert!(p.criar.is_empty() && p.renomear.is_empty());
    }

    #[test]
    fn linha_5_mesmo_nome_com_espacos_diferentes() {
        let base = Base {
            vivos: vec![vivo(1, "5511987650004", "Dora  Alves")],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650004", " Dora Alves ")], &base, &SEM_TETO);
        assert_eq!(p.contagens.sem_alteracao, 1);
        assert!(p.renomear.is_empty());
    }

    #[test]
    fn linha_5_outro_nome_renomeia_pela_variante() {
        let base = Base {
            vivos: vec![vivo(7, "551187650005", "Edu")],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650005", "Eduardo")], &base, &SEM_TETO);
        assert_eq!(p.contagens.nomes_a_atualizar, 1);
        assert_eq!(
            p.renomear,
            vec![Renomeacao {
                contato_id: 7,
                nome_anterior: Some("Edu".into()),
                nome_novo: "Eduardo".into(),
            }]
        );
        assert_eq!(p.contagens.a_aplicar(), 1);
    }

    #[test]
    fn numero_secundario_e_reconhecido_e_nao_renomeia() {
        let mut secundario = vivo(7, "5511987650015", "Ana");
        secundario.principal = false;
        let base = Base {
            vivos: vec![secundario],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650015", "Ana Trabalho")], &base, &SEM_TETO);
        assert_eq!(p.contagens.sem_alteracao, 1);
        assert_eq!(p.contagens.novos, 0);
        assert!(p.renomear.is_empty() && p.criar.is_empty());
    }

    #[test]
    fn linha_5_cliente_protegido_pela_opcao() {
        let mut de_cliente = vivo(8, "5511987650006", "Fabi — Financeiro");
        de_cliente.vinculado_a_cliente = true;
        let base = Base {
            vivos: vec![de_cliente],
            ..Default::default()
        };
        let sem_protecao = classificar(&[item("5511987650006", "Fabiana")], &base, &SEM_TETO);
        assert_eq!(sem_protecao.contagens.nomes_a_atualizar, 1);
        assert_eq!(sem_protecao.contagens.nomes_de_clientes_a_atualizar, 1);
        let protegido = classificar(
            &[item("5511987650006", "Fabiana")],
            &base,
            &Opcoes {
                nao_renomear_de_clientes: true,
                ..SEM_TETO
            },
        );
        assert_eq!(protegido.contagens.nomes_a_atualizar, 0);
        assert_eq!(protegido.contagens.nomes_de_clientes_a_atualizar, 1);
        assert!(protegido.renomear.is_empty());
    }

    #[test]
    fn linha_5_nome_vazio_nao_apaga() {
        let base = Base {
            vivos: vec![vivo(9, "5511987650007", "Gil")],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650007", "  ")], &base, &SEM_TETO);
        assert_eq!(p.contagens.sem_alteracao, 1);
        assert!(p.renomear.is_empty());
    }

    #[test]
    fn linha_6_excluido_nao_volta() {
        let base = Base {
            telefones_excluidos: vec!["551187650008".into()],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650008", "Hugo")], &base, &SEM_TETO);
        assert_eq!(p.contagens.excluidos_antes, 1);
        assert!(p.criar.is_empty());
    }

    #[test]
    fn linha_6_excluido_com_vivo_do_mesmo_numero_conta_o_vivo() {
        let base = Base {
            vivos: vec![vivo(3, "5511987650009", "Ivo")],
            telefones_excluidos: vec!["5511987650009".into()],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650009", "Ivo")], &base, &SEM_TETO);
        assert_eq!(p.contagens.sem_alteracao, 1);
        assert_eq!(p.contagens.excluidos_antes, 0);
    }

    #[test]
    fn linha_7_novo_com_nome_arrumado() {
        let p = classificar(
            &[item("5511987650010", " Ju   Lima ")],
            &Base::default(),
            &SEM_TETO,
        );
        assert_eq!(p.contagens.novos, 1);
        assert_eq!(p.criar, vec![item("5511987650010", "Ju Lima")]);
    }

    #[test]
    fn teto_aplica_os_primeiros_pelo_telefone_e_deixa_o_resto() {
        let itens = [
            item("5511987650013", "C"),
            item("5511987650011", "A"),
            item("5511987650012", "B"),
        ];
        let p = classificar(
            &itens,
            &Base::default(),
            &Opcoes {
                nao_renomear_de_clientes: false,
                teto: 2,
            },
        );
        assert_eq!(p.contagens.novos, 3);
        assert_eq!(p.contagens.acima_do_teto, 1);
        assert_eq!(p.contagens.a_aplicar(), 2);
        let telefones: Vec<&str> = p
            .criar
            .iter()
            .map(|i| i.numeros[0].telefone.as_str())
            .collect();
        assert_eq!(telefones, vec!["5511987650011", "5511987650012"]);
    }
    const A: &str = "5511987650101";
    const B: &str = "5511987650102";
    const C: &str = "551133330103";

    #[test]
    fn cartao_novo_cria_um_contato_com_o_preferido_na_frente() {
        let p = classificar(
            &[
                cartao(
                    "Ana Exemplo",
                    &[
                        (C, "casa", false),
                        (A, "celular", false),
                        (B, "trabalho", true),
                    ],
                ),
                cartao(
                    "Bia",
                    &[
                        ("551133330104", "casa", false),
                        ("5511987650105", "celular", false),
                    ],
                ),
            ],
            &Base::default(),
            &SEM_TETO,
        );
        assert_eq!(p.contagens.novos, 2);
        assert_eq!(p.contagens.a_aplicar(), 2);
        let ordem = |i: usize| -> Vec<&str> {
            p.criar[i]
                .numeros
                .iter()
                .map(|n| n.telefone.as_str())
                .collect()
        };
        assert_eq!(ordem(0), vec![B, C, A]);
        assert_eq!(ordem(1), vec!["5511987650105", "551133330104"]);
    }

    #[test]
    fn cartao_com_um_conhecido_acrescenta_so_o_novo() {
        let base = Base {
            vivos: vec![vivo(1, A, "Ana")],
            ..Default::default()
        };
        let p = classificar(
            &[cartao(
                "Ana",
                &[(A, "celular", false), (B, "trabalho", false)],
            )],
            &base,
            &SEM_TETO,
        );
        assert_eq!(p.contagens.numeros_a_acrescentar, 1);
        assert_eq!(p.contagens.a_aplicar(), 1);
        assert!(p.criar.is_empty() && p.renomear.is_empty());
        assert_eq!(p.acrescentar[0].contato_id, 1);
        assert_eq!(p.acrescentar[0].numeros[0].telefone, B);
    }

    #[test]
    fn cartao_de_dois_contatos_nao_altera_nenhum() {
        let base = Base {
            vivos: vec![vivo(2, A, "Ana"), vivo(1, B, "Ana Trabalho")],
            ..Default::default()
        };
        let p = classificar(
            &[cartao(
                "Outra",
                &[
                    (A, "celular", false),
                    (B, "celular", false),
                    (C, "casa", false),
                ],
            )],
            &base,
            &SEM_TETO,
        );
        assert_eq!(p.contagens.a_revisar, 1);
        assert_eq!(p.a_revisar, vec![vec![1, 2]]);
        assert_eq!(p.contagens.a_aplicar(), 0);
        assert!(p.criar.is_empty() && p.renomear.is_empty() && p.acrescentar.is_empty());
    }

    #[test]
    fn numero_ignorado_ou_de_excluido_fica_de_fora_do_cartao() {
        let base = Base {
            telefones_na_lista: vec![A.into()],
            telefones_excluidos: vec![C.into()],
            ..Default::default()
        };
        let p = classificar(
            &[cartao(
                "Ana",
                &[
                    (A, "celular", false),
                    (B, "celular", false),
                    (C, "casa", false),
                ],
            )],
            &base,
            &SEM_TETO,
        );
        assert_eq!(p.contagens.novos, 1);
        assert_eq!(p.contagens.numeros_ignorados, 1);
        assert_eq!(p.contagens.numeros_de_excluidos, 1);
        assert_eq!(p.criar[0].numeros.len(), 1);
        assert_eq!(p.criar[0].numeros[0].telefone, B);
    }

    #[test]
    fn teto_por_contato_e_teto_do_lote_nao_cortam_cartao_ao_meio() {
        let mut quase_cheio = vivo(1, A, "Ana");
        quase_cheio.total_de_numeros = TETO_NUMEROS - 1;
        let base = Base {
            vivos: vec![quase_cheio],
            ..Default::default()
        };
        let itens = [cartao(
            "Ana Nova",
            &[
                (A, "celular", false),
                (B, "celular", false),
                (C, "casa", false),
            ],
        )];
        let p = classificar(&itens, &base, &SEM_TETO);
        assert_eq!(p.contagens.numeros_a_acrescentar, 1);
        assert_eq!(p.contagens.numeros_alem_do_limite, 1);
        assert_eq!(p.contagens.a_aplicar(), 2);

        // Nome e número somam 2: com teto 1, o cartão inteiro espera.
        let p = classificar(
            &itens,
            &base,
            &Opcoes {
                nao_renomear_de_clientes: false,
                teto: 1,
            },
        );
        assert_eq!(p.contagens.acima_do_teto, 2);
        assert_eq!(p.contagens.a_aplicar(), 0);
        assert!(p.renomear.is_empty() && p.acrescentar.is_empty());
    }
}
