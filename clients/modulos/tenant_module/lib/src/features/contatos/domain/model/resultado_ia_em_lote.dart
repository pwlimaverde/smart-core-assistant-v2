import 'package:meta/meta.dart';

/// F6 — o que o servidor contou (simulação) ou alterou (confirmação) no
/// "Ativar/Desativar IA de todos".
@immutable
class ResultadoIaEmLote {
  /// `true` quando foi só a contagem (primeiro passo).
  final bool simulacao;

  /// `true` só quando a confirmação alterou o banco. `false` na simulação e
  /// quando a contagem mudou entre a simulação e a confirmação.
  final bool aplicado;

  /// Ativos que casam com a busca.
  final int totalNoFiltro;

  /// Quantos mudam (simulação) ou mudaram (confirmação aplicada).
  final int aAlterar;

  /// Já estavam no estado pedido: não são tocados.
  final int jaNoEstado;

  /// Inativos que casam com a busca: ficam fora do lote.
  final int ignoradosInativos;

  /// A2 (plano 44) — ativos na lista branca: casam com a busca, mas ficam
  /// fora do lote (o `iaAtiva` deles não muda).
  final int naListaBranca;

  const ResultadoIaEmLote({
    required this.simulacao,
    required this.aplicado,
    required this.totalNoFiltro,
    required this.aAlterar,
    required this.jaNoEstado,
    required this.ignoradosInativos,
    this.naListaBranca = 0,
  });
}
