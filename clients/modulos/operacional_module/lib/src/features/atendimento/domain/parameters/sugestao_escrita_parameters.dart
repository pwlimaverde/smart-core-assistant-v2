import 'package:return_success_or_error/return_success_or_error.dart';

final class ObterSugestaoEscritaParameters extends Parameters {
  final int atendimentoId;

  const ObterSugestaoEscritaParameters({required this.atendimentoId});
}

final class DefinirSugestaoEscritaParameters extends Parameters {
  /// Nulo = todas as conversas de quem pede.
  final int? atendimentoId;
  final bool ligada;

  const DefinirSugestaoEscritaParameters({
    required this.ligada,
    this.atendimentoId,
  });
}

/// O texto é o que o atendente está escrevendo: não vai a log nenhum.
final class SugerirEscritaParameters extends Parameters {
  final int atendimentoId;
  final String texto;

  const SugerirEscritaParameters({
    required this.atendimentoId,
    required this.texto,
  });
}
