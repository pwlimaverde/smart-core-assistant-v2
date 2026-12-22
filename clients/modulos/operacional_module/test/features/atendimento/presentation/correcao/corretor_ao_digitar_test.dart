import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:operacional_module/src/features/atendimento/presentation/correcao/corretor_ao_digitar.dart';

/// Um campo de texto mínimo: cada edição passa pelo corretor.
class _Campo {
  final corretor = CorretorAoDigitar();
  TextEditingValue valor = const TextEditingValue(
    selection: TextSelection.collapsed(offset: 0),
  );

  void inserir(String trecho) {
    final em = valor.selection.baseOffset;
    _mudar(
      valor.text.replaceRange(em, em, trecho),
      TextSelection.collapsed(offset: em + trecho.length),
    );
  }

  void digitar(String texto) => texto.split('').forEach(inserir);

  void backspace() {
    final em = valor.selection.baseOffset;
    _mudar(
      valor.text.replaceRange(em - 1, em, ''),
      TextSelection.collapsed(offset: em - 1),
    );
  }

  void _mudar(String texto, TextSelection selecao) =>
      valor = corretor.formatEditUpdate(
        valor,
        TextEditingValue(text: texto, selection: selecao),
      );

  void limpar() => valor = const TextEditingValue(
    selection: TextSelection.collapsed(offset: 0),
  );
}

void main() {
  late _Campo campo;
  setUp(() => campo = _Campo());

  test('corrige no espaço e na pontuação, com o cursor no lugar', () {
    campo.digitar('nao sei se voce, amigo');
    expect(campo.valor.text, 'Não sei se você, amigo');
    expect(campo.valor.selection.baseOffset, campo.valor.text.length);
    campo.digitar(' vem concerteza ');
    expect(campo.valor.text, 'Não sei se você, amigo vem com certeza ');
    expect(campo.valor.selection.baseOffset, campo.valor.text.length);
  });

  test('ponto espera o espaço: pode ser um endereço', () {
    campo.digitar('Veja voce.com e nao.');
    expect(campo.valor.text, 'Veja voce.com e nao.');
    campo.digitar(' ');
    expect(campo.valor.text, 'Veja voce.com e não. ');
  });

  test('corrige no meio do texto sem mexer no resto', () {
    campo
      ..digitar('Eu  sei')
      ..valor = campo.valor.copyWith(
        selection: const TextSelection.collapsed(offset: 3),
      )
      ..digitar('nao ');
    expect(campo.valor.text, 'Eu não  sei');
    expect(campo.valor.selection.baseOffset, 7);
  });

  test('Backspace logo depois desfaz e não corrige de novo na mensagem', () {
    campo
      ..digitar('Eu nao ')
      ..backspace();
    expect(campo.valor.text, 'Eu nao ');
    expect(campo.valor.selection.baseOffset, 7);
    campo.digitar('digo nao ');
    expect(campo.valor.text, 'Eu nao digo nao ');

    // Mensagem nova: a recusa não vale mais.
    campo
      ..limpar()
      ..digitar('Eu nao ');
    expect(campo.valor.text, 'Eu não ');
  });

  test('Backspace depois de outra tecla só apaga', () {
    campo
      ..digitar('Eu nao s')
      ..backspace()
      ..backspace();
    expect(campo.valor.text, 'Eu não');
  });

  test('texto colado, seleção trocada e acento em composição ficam iguais', () {
    campo.inserir('nao sei ');
    expect(campo.valor.text, 'nao sei ');

    final corretor = CorretorAoDigitar();
    const selecionado = TextEditingValue(
      text: 'eu nao',
      selection: TextSelection(baseOffset: 3, extentOffset: 6),
    );
    const trocado = TextEditingValue(
      text: 'eu ',
      selection: TextSelection.collapsed(offset: 3),
    );
    expect(corretor.formatEditUpdate(selecionado, trocado), trocado);

    const antes = TextEditingValue(
      text: 'eu nao',
      selection: TextSelection.collapsed(offset: 6),
    );
    const compondo = TextEditingValue(
      text: 'eu nao ',
      selection: TextSelection.collapsed(offset: 7),
      composing: TextRange(start: 3, end: 7),
    );
    expect(corretor.formatEditUpdate(antes, compondo), compondo);
  });
}
