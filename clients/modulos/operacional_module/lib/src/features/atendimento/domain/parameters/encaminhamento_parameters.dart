import 'package:return_success_or_error/return_success_or_error.dart';

/// Atendimentos em aberto que podem receber a mensagem [mensagemId].
final class ListarDestinosEncaminhamentoParameters extends Parameters {
  final int mensagemId;

  /// Nome ou número; vazio traz os mais recentes.
  final String busca;

  const ListarDestinosEncaminhamentoParameters({
    required this.mensagemId,
    this.busca = '',
  });
}

/// Encaminha as mensagens de uma conversa para os atendimentos marcados.
final class EncaminharMensagensParameters extends Parameters {
  /// Todas da mesma conversa; saem na ordem dela.
  final List<int> mensagemIds;

  /// Na ordem em que foram marcados: é a ordem de saída.
  final List<int> atendimentoIds;

  /// Só com uma mídia: troca a legenda original (vazia = sem legenda). Nulo =
  /// cada mensagem leva o texto ou a legenda que já tem.
  final String? legenda;

  /// Identifica o pedido: repetir com o mesmo id não envia de novo.
  final String actionId;

  const EncaminharMensagensParameters({
    required this.mensagemIds,
    required this.atendimentoIds,
    required this.actionId,
    this.legenda,
  });
}
