//! A regra de atualização da importação (tabela B-D3 do plano 44).
//!
//! Vale para o arquivo e para a agenda do WhatsApp. Cada item é classificado
//! na ordem abaixo, e vale a primeira linha que casar:
//!
//! | # | Caso | Ação |
//! |---|---|---|
//! | 1 | Sem telefone válido | não entra (contado pela leitura) |
//! | 2 | Repetido no próprio lote | fica a primeira ocorrência |
//! | 3 | Número na lista branca | nada muda |
//! | 4 | Contato vivo com o mesmo nome | nada muda ("sem alteração") |
//! | 5 | Contato vivo com outro nome | atualiza só o nome (histórico), e só pelo número principal |
//! | 6 | Nome vazio para contato existente | nada muda |
//! | 7 | Só existe contato excluído | não recria ("excluído antes") |
//! | 8 | Número que não está no sistema | cria |
//! | 9 | Contato que sumiu da fonte | nada muda (não é visto aqui) |
//!
//! O teto conta **alterações** (novos + renomeados), na ordem do telefone
//! canônico: o que passa do teto fica para o próximo clique (B-D7).

use std::collections::{HashMap, HashSet};

use domain_whatsapp::telefone::variantes;
use serde::Serialize;

use crate::item::{arrumar_nome, ItemDeAgenda};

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

    /// O que a confirmação vai aplicar: novos e renomeados dentro do teto. É
    /// o número que a tela mostra no botão e manda de volta como `esperado`.
    pub fn a_aplicar(&self) -> i64 {
        self.novos + self.nomes_a_atualizar - self.acima_do_teto
    }
}

/// Um nome a trocar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renomeacao {
    pub contato_id: i32,
    pub nome_anterior: Option<String>,
    pub nome_novo: String,
}

/// O que aplicar: os contatos a criar, os nomes a trocar e as contagens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plano {
    pub criar: Vec<ItemDeAgenda>,
    pub renomear: Vec<Renomeacao>,
    pub contagens: Contagens,
}

/// Classifica os itens contra a base, pela tabela B-D3.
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

    // Ordem do telefone canônico: o teto corta sempre no mesmo ponto, e o
    // clique seguinte só encontra o restante.
    let mut ordenados: Vec<&ItemDeAgenda> = itens.iter().collect();
    ordenados.sort_by(|a, b| a.telefone.cmp(&b.telefone));

    let mut plano = Plano::default();
    let mut vistos: HashSet<String> = HashSet::new();
    let mut aplicadas = 0usize;
    for item in ordenados {
        let formas = variantes(&item.telefone);
        // 2. Repetido no lote.
        if formas.iter().any(|f| vistos.contains(f)) {
            plano.contagens.duplicados += 1;
            continue;
        }
        vistos.extend(formas.iter().cloned());

        let vivo = formas.iter().find_map(|f| vivos.get(f).copied());
        // 3. Lista branca: pelo contato ou por qualquer forma do número.
        if vivo.is_some_and(|v| v.na_lista_branca) || formas.iter().any(|f| na_lista.contains(f)) {
            plano.contagens.na_lista_branca += 1;
            continue;
        }
        let nome = arrumar_nome(&item.nome);
        if let Some(v) = vivo {
            let atual = arrumar_nome(v.nome.as_deref().unwrap_or(""));
            // 6 e 4. Nome vazio na fonte, ou o mesmo nome; e número secundário.
            if nome.is_empty() || nome == atual || !v.principal {
                plano.contagens.sem_alteracao += 1;
                continue;
            }
            // 5. Outro nome.
            if v.vinculado_a_cliente {
                plano.contagens.nomes_de_clientes_a_atualizar += 1;
                if opcoes.nao_renomear_de_clientes {
                    continue;
                }
            }
            plano.contagens.nomes_a_atualizar += 1;
            if aplicadas < opcoes.teto {
                aplicadas += 1;
                plano.renomear.push(Renomeacao {
                    contato_id: v.id,
                    nome_anterior: v.nome.clone(),
                    nome_novo: nome,
                });
            } else {
                plano.contagens.acima_do_teto += 1;
            }
            continue;
        }
        // 7. Só existe excluído.
        if formas.iter().any(|f| excluidos.contains(f)) {
            plano.contagens.excluidos_antes += 1;
            continue;
        }
        // 8. Novo.
        plano.contagens.novos += 1;
        if aplicadas < opcoes.teto {
            aplicadas += 1;
            plano.criar.push(ItemDeAgenda {
                telefone: item.telefone.clone(),
                nome,
            });
        } else {
            plano.contagens.acima_do_teto += 1;
        }
    }
    plano
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(telefone: &str, nome: &str) -> ItemDeAgenda {
        ItemDeAgenda {
            telefone: telefone.into(),
            nome: nome.into(),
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
    fn linha_4_mesmo_nome_com_espacos_diferentes() {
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
    fn linha_6_nome_vazio_nao_apaga() {
        let base = Base {
            vivos: vec![vivo(9, "5511987650007", "Gil")],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650007", "  ")], &base, &SEM_TETO);
        assert_eq!(p.contagens.sem_alteracao, 1);
        assert!(p.renomear.is_empty());
    }

    #[test]
    fn linha_7_excluido_nao_volta() {
        let base = Base {
            telefones_excluidos: vec!["551187650008".into()],
            ..Default::default()
        };
        let p = classificar(&[item("5511987650008", "Hugo")], &base, &SEM_TETO);
        assert_eq!(p.contagens.excluidos_antes, 1);
        assert!(p.criar.is_empty());
    }

    #[test]
    fn linha_7_excluido_com_vivo_do_mesmo_numero_conta_o_vivo() {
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
    fn linha_8_novo_com_nome_arrumado() {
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
        let telefones: Vec<&str> = p.criar.iter().map(|i| i.telefone.as_str()).collect();
        assert_eq!(telefones, vec!["5511987650011", "5511987650012"]);
    }
}
