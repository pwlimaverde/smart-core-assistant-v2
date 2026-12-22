import 'package:meta/meta.dart';

/// D2 (plano 44) — as contagens da prévia e do lote de importação (arquivo e
/// agenda do WhatsApp).
@immutable
class ContagensImportacao {
  final int novos;
  final int nomesAAtualizar;
  final int semAlteracao;
  final int excluidosAntes;
  final int naListaBranca;
  final int semTelefone;
  final int duplicados;

  /// Ligados a cliente com outro nome na fonte (renomeados, ou protegidos
  /// pela opção "não atualizar nomes de contatos vinculados a clientes").
  final int nomesDeClientesAAtualizar;
  final int soNomeDePerfil;
  final int gruposEOutros;

  /// Alterações que ficam para o próximo clique (agenda acima de 5.000).
  final int acimaDoTeto;

  /// O que a confirmação aplica: é o número do botão e o `esperado`.
  final int aAplicar;

  /// Números novos em contatos que já existem.
  final int numerosAAcrescentar;

  /// Cartões com números de dois ou mais contatos: nada é gravado neles.
  final int aRevisar;

  /// Números deixados de fora de cartões que entram.
  final int numerosIgnorados;
  final int numerosDeExcluidos;
  final int numerosAlemDoLimite;

  const ContagensImportacao({
    this.novos = 0,
    this.nomesAAtualizar = 0,
    this.semAlteracao = 0,
    this.excluidosAntes = 0,
    this.naListaBranca = 0,
    this.semTelefone = 0,
    this.duplicados = 0,
    this.nomesDeClientesAAtualizar = 0,
    this.soNomeDePerfil = 0,
    this.gruposEOutros = 0,
    this.acimaDoTeto = 0,
    this.aAplicar = 0,
    this.numerosAAcrescentar = 0,
    this.aRevisar = 0,
    this.numerosIgnorados = 0,
    this.numerosDeExcluidos = 0,
    this.numerosAlemDoLimite = 0,
  });
}

/// Uma linha do arquivo que não virou contato: número da linha e motivo.
@immutable
class ErroDeLinhaImportacao {
  final int linha;
  final String motivo;

  const ErroDeLinhaImportacao({required this.linha, required this.motivo});
}

/// O que o servidor respondeu à prévia ou à confirmação de um arquivo.
@immutable
class ResultadoImportacaoArquivo {
  final bool simulacao;

  /// `true` só quando a confirmação gravou. `false` com `simulacao = false`
  /// quer dizer que a contagem mudou (ou o arquivo não é o da prévia): nada
  /// foi gravado e a tela mostra a prévia nova.
  final bool aplicado;
  final ContagensImportacao contagens;
  final String formato;
  final String conteudoSha256;
  final int importacaoId;
  final List<ErroDeLinhaImportacao> erros;
  final int totalErros;
  final int camposDesconhecidos;
  final int acentosSuspeitos;
  final List<String> exemplosAcentos;

  /// CSV sem nome ou telefone reconhecido: a tela pede o mapeamento.
  final bool precisaMapeamento;
  final List<String> colunas;
  final List<List<String>> amostra;
  final int registrosNoArquivo;
  final int numerosGerados;

  const ResultadoImportacaoArquivo({
    required this.simulacao,
    required this.aplicado,
    this.contagens = const ContagensImportacao(),
    this.formato = '',
    this.conteudoSha256 = '',
    this.importacaoId = 0,
    this.erros = const [],
    this.totalErros = 0,
    this.camposDesconhecidos = 0,
    this.acentosSuspeitos = 0,
    this.exemplosAcentos = const [],
    this.precisaMapeamento = false,
    this.colunas = const [],
    this.amostra = const [],
    this.registrosNoArquivo = 0,
    this.numerosGerados = 0,
  });
}

/// Colunas escolhidas para um CSV de cabeçalho desconhecido (-1 = ausente).
@immutable
class MapeamentoColunas {
  final int colunaNome;
  final int colunaSobrenome;
  final List<int> colunasTelefone;

  const MapeamentoColunas({
    required this.colunaNome,
    this.colunaSobrenome = -1,
    required this.colunasTelefone,
  });
}

/// Um lote na lista de importações.
@immutable
class LoteDeImportacao {
  final int id;
  final DateTime criadoEm;

  /// `agenda_whatsapp` | `arquivo`.
  final String origem;

  /// `pareamento` | `botao` | `arquivo`.
  final String gatilho;
  final int criados;
  final int renomeados;
  final int removiveis;

  /// Números acrescentados a contatos que já existiam, e os que o "Desfazer"
  /// ainda pode tirar.
  final int numeros;
  final int numerosRemoviveis;
  final bool desfeita;
  final bool podeDesfazer;

  const LoteDeImportacao({
    required this.id,
    required this.criadoEm,
    required this.origem,
    required this.gatilho,
    required this.criados,
    required this.renomeados,
    required this.removiveis,
    this.numeros = 0,
    this.numerosRemoviveis = 0,
    required this.desfeita,
    required this.podeDesfazer,
  });

  /// Lote que só atualizou nomes: não há o que desfazer (B-D8).
  bool get soRenomeou => criados == 0 && numeros == 0 && renomeados > 0;
}

/// O resultado do "Desfazer".
@immutable
class ResultadoDesfazer {
  final int removidos;
  final int mantidos;
  final int numerosRemovidos;

  const ResultadoDesfazer({
    required this.removidos,
    required this.mantidos,
    this.numerosRemovidos = 0,
  });
}
