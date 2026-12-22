import 'package:return_success_or_error/return_success_or_error.dart';

/// Atendimentos em aberto que podem receber a mídia de [mensagemId].
final class ListarDestinosEncaminhamentoParameters extends Parameters {
  final int mensagemId;

  /// Nome ou número; vazio traz os mais recentes.
  final String busca;

  const ListarDestinosEncaminhamentoParameters({
    required this.mensagemId,
    this.busca = '',
  });
}

/// Encaminha a mídia de [mensagemId] para os atendimentos marcados.
final class EncaminharMidiaParameters extends Parameters {
  final int mensagemId;

  /// Na ordem em que foram marcados: é a ordem de saída.
  final List<int> atendimentoIds;
  final String legenda;

  /// Identifica o pedido: repetir com o mesmo id não envia de novo.
  final String actionId;

  const EncaminharMidiaParameters({
    required this.mensagemId,
    required this.atendimentoIds,
    required this.actionId,
    this.legenda = '',
  });
}
