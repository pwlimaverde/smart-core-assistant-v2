import 'package:meta/meta.dart';

/// F5 (plano 47) — um dos dois contatos de uma junção.
@immutable
class ContatoDaUniao {
  final int id;
  final String nome;
  final String telefone;
  final String empresa;
  final DateTime criadoEm;
  final int numeros;
  final int emails;
  final int empresas;
  final int conversas;
  final int conversasAbertas;
  final bool iaAtiva;

  /// Algum número dele está na lista branca.
  final bool comNumeroIgnorado;

  const ContatoDaUniao({
    required this.id,
    required this.nome,
    required this.telefone,
    required this.criadoEm,
    this.empresa = '',
    this.numeros = 0,
    this.emails = 0,
    this.empresas = 0,
    this.conversas = 0,
    this.conversasAbertas = 0,
    this.iaAtiva = true,
    this.comNumeroIgnorado = false,
  });

  String get exibicao => nome.isNotEmpty
      ? nome
      : telefone.isNotEmpty
      ? telefone
      : 'Sem identificação';
}

/// Um campo preenchido nos dois contatos com valores diferentes.
@immutable
class ConflitoDaUniao {
  /// `nome`, `cargo`, `setor` ou `segmento`.
  final String campo;
  final String doPrincipal;
  final String doUnido;

  const ConflitoDaUniao({
    required this.campo,
    required this.doPrincipal,
    required this.doUnido,
  });
}

/// O que vai acontecer se os dois forem juntados.
@immutable
class PreviaDaUniao {
  /// O que fica.
  final ContatoDaUniao principal;

  /// O que sai; o que é dele passa ao principal.
  final ContatoDaUniao unido;
  final List<ConflitoDaUniao> conflitos;

  /// A IA depois de juntar (diferente nos dois = desligada).
  final bool iaAtiva;

  /// O estado dos dois contatos: volta ao servidor na confirmação, que recusa
  /// se algo mudou no meio.
  final String resumo;

  const PreviaDaUniao({
    required this.principal,
    required this.unido,
    required this.iaAtiva,
    required this.resumo,
    this.conflitos = const [],
  });
}

@immutable
class ResultadoDaUniao {
  final int uniaoId;
  final int conversas;
  final int numeros;

  const ResultadoDaUniao({
    required this.uniaoId,
    required this.conversas,
    required this.numeros,
  });
}

/// Uma junção já feita.
@immutable
class UniaoFeita {
  final int id;
  final String principalNome;
  final String unidoNome;
  final int conversas;
  final DateTime criadoEm;
  final DateTime expiraEm;
  final String feitaPor;
  final bool desfeita;
  final bool podeDesfazer;

  const UniaoFeita({
    required this.id,
    required this.principalNome,
    required this.unidoNome,
    required this.criadoEm,
    required this.expiraEm,
    this.conversas = 0,
    this.feitaPor = '',
    this.desfeita = false,
    this.podeDesfazer = false,
  });
}

@immutable
class ResultadoDesfazerUniao {
  /// Campos editados depois da junção: ficaram como estão no principal.
  final List<String> camposMantidos;
  final int conversas;

  const ResultadoDesfazerUniao({
    this.camposMantidos = const [],
    this.conversas = 0,
  });
}

/// Os nomes dos campos do cadastro como a pessoa os vê.
const nomesDosCamposDaUniao = {
  'nome': 'Nome',
  'cargo': 'Cargo',
  'setor': 'Setor',
  'segmento': 'Segmento',
  'observacoes': 'Observações',
  'ia_ativa': 'IA',
};
