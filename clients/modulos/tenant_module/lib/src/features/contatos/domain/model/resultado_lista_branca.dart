import 'package:meta/meta.dart';

/// A2 (plano 44) — o que o servidor respondeu ao "Adicionar à lista branca"
/// ou "Retirar da lista branca" de um contato.
@immutable
class ResultadoListaBranca {
  /// Estado depois do pedido (na simulação, o estado atual).
  final bool naLista;

  /// Atendimentos abertos do contato: continuam no quadro, e o diálogo de
  /// confirmação avisa quantos são.
  final int atendimentosAbertos;

  /// `true` só quando o banco mudou.
  final bool alterado;

  const ResultadoListaBranca({
    required this.naLista,
    required this.atendimentosAbertos,
    required this.alterado,
  });
}
