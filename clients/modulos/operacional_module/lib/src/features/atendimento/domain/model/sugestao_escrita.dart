import 'package:meta/meta.dart';

/// Quem decidiu se a sugestão está ligada: a escolha mais específica vence.
enum OrigemDaPreferencia { conversa, usuario, empresa }

/// Plano 46 — o que vale para o atendente nesta conversa.
@immutable
final class PreferenciaDeSugestao {
  /// `false` = bloqueada pela empresa: o controle não aparece.
  final bool disponivel;
  final bool ligada;
  final OrigemDaPreferencia origem;

  /// Tempo sem digitar até pedir a sugestão.
  final Duration pausa;
  final int minCaracteres;
  final int maxCaracteres;

  const PreferenciaDeSugestao({
    required this.disponivel,
    required this.ligada,
    this.origem = OrigemDaPreferencia.empresa,
    this.pausa = const Duration(seconds: 1),
    this.minCaracteres = 15,
    this.maxCaracteres = 1000,
  });

  /// Com menos palavras não há frase para melhorar ("ok, obrigado").
  static const minimoDePalavras = 3;

  /// O texto tem tamanho para valer um pedido? O servidor confere de novo.
  bool aceita(String texto) {
    final limpo = texto.trim();
    final caracteres = limpo.runes.length;
    return caracteres >= minCaracteres &&
        caracteres <= maxCaracteres &&
        limpo.split(RegExp(r'\s+')).length >= minimoDePalavras;
  }
}

/// O desfecho de um pedido. Falha da IA e limite são situações, não erros: a
/// tela só deixa de mostrar a sugestão.
enum SituacaoDaSugestao {
  sugerida,
  semMudanca,
  desligada,
  limite,
  indisponivel,
  descartada,
}

@immutable
final class SugestaoDeEscrita {
  final SituacaoDaSugestao situacao;

  /// Só em [SituacaoDaSugestao.sugerida].
  final String texto;

  const SugestaoDeEscrita(this.situacao, [this.texto = '']);
}
