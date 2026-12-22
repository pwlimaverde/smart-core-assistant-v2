import 'package:flutter/services.dart';

import '../../domain/correcao/corretor_local.dart';

/// Plano 46 — corrige a palavra quando ela termina (espaço ou pontuação).
///
/// Só age no caractere digitado: texto colado e troca feita por código passam
/// intactos. O Backspace logo depois desfaz, e a palavra não é corrigida de novo
/// naquela mensagem. Sem IA, sem rede e sem log.
final class CorretorAoDigitar extends TextInputFormatter {
  /// Ponto e dois-pontos ficam de fora: "voce.com" pode ser um endereço. A
  /// palavra antes deles é corrigida no espaço seguinte.
  static const _gatilhos = {' ', '\n', ',', ';', '!', '?'};

  final _ignoradas = <String>{};

  /// A última correção, enquanto o Backspace ainda pode desfazê-la.
  ({TextEditingValue digitado, TextEditingValue corrigido, String palavra})?
  _ultima;

  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue newValue,
  ) {
    final ultima = _ultima;
    _ultima = null;
    // Campo vazio = mensagem nova: as recusas da anterior não valem mais.
    if (oldValue.text.isEmpty) _ignoradas.clear();

    if (ultima != null &&
        oldValue.text == ultima.corrigido.text &&
        oldValue.selection == ultima.corrigido.selection &&
        _apagouUm(oldValue, newValue)) {
      _ignoradas.add(ultima.palavra.toLowerCase());
      return ultima.digitado;
    }

    final posicao = _posicaoDoGatilho(oldValue, newValue);
    if (posicao == null) return newValue;
    final troca = corrigirPalavraAntesDe(
      newValue.text,
      posicao,
      ignoradas: _ignoradas,
    );
    if (troca == null) return newValue;

    final corrigido = TextEditingValue(
      text: newValue.text.replaceRange(troca.inicio, troca.fim, troca.nova),
      selection: TextSelection.collapsed(
        offset:
            newValue.selection.baseOffset +
            troca.nova.length -
            troca.original.length,
      ),
    );
    _ultima = (
      digitado: newValue.copyWith(composing: TextRange.empty),
      corrigido: corrigido,
      palavra: troca.original,
    );
    return corrigido;
  }

  /// Onde entrou o caractere que termina a palavra; `null` para qualquer outra
  /// mudança.
  static int? _posicaoDoGatilho(
    TextEditingValue antes,
    TextEditingValue depois,
  ) {
    if (!antes.selection.isValid || !antes.selection.isCollapsed) return null;
    if (depois.composing.isValid && !depois.composing.isCollapsed) return null;
    final posicao = antes.selection.baseOffset;
    if (depois.text.length != antes.text.length + 1 ||
        depois.selection != TextSelection.collapsed(offset: posicao + 1) ||
        !_gatilhos.contains(depois.text[posicao])) {
      return null;
    }
    final semOGatilho = depois.text.replaceRange(posicao, posicao + 1, '');
    return semOGatilho == antes.text ? posicao : null;
  }

  static bool _apagouUm(TextEditingValue antes, TextEditingValue depois) {
    final posicao = antes.selection.baseOffset;
    return posicao > 0 &&
        depois.text == antes.text.replaceRange(posicao - 1, posicao, '');
  }
}
