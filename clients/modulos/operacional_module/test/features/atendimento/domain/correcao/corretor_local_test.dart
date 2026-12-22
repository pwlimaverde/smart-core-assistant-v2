import 'package:flutter_test/flutter_test.dart';
import 'package:operacional_module/src/features/atendimento/domain/correcao/correcoes_seguras.dart';
import 'package:operacional_module/src/features/atendimento/domain/correcao/corretor_local.dart';

String _corrigir(String texto, {Set<String> ignoradas = const {}}) {
  final troca = corrigirPalavraAntesDe(
    texto,
    texto.length,
    ignoradas: ignoradas,
  );
  return troca == null
      ? texto
      : texto.replaceRange(troca.inicio, troca.fim, troca.nova);
}

void main() {
  test('corrige a última palavra e mantém a caixa e os sinais', () {
    for (final (entrada, saida) in [
      ('eu nao', 'eu não'),
      ('eu Nao', 'eu Não'),
      ('eu NAO', 'eu NÃO'),
      ('eu NaO', 'eu NaO'),
      ('fica (amanha)', 'fica (amanhã)'),
      ('fica *amanha*', 'fica *amanhã*'),
      ('fica amanha.', 'fica amanhã.'),
      ('vou concerteza', 'vou com certeza'),
      ('nao sei', 'nao sei'),
    ]) {
      expect(_corrigir(entrada), saida, reason: entrada);
    }
  });

  test('põe maiúscula só no começo da mensagem', () {
    for (final (entrada, saida) in [
      ('bom', 'Bom'),
      ('  nao', '  Não'),
      ('*bom', '*Bom'),
      ('bom dia', 'bom dia'),
      ('iPhone', 'iPhone'),
      ('Bom dia. tudo', 'Bom dia. tudo'),
    ]) {
      expect(_corrigir(entrada), saida, reason: entrada);
    }
  });

  test('não mexe em link, e-mail, número nem palavra composta', () {
    for (final texto in [
      'veja www.voce.com.br',
      'veja voce@nao.com',
      'veja https://site.com/nao',
      'veja nao2',
      'veja nao-voce',
      'voce.com',
      'veja 123',
      'veja ',
    ]) {
      expect(_corrigir(texto), texto);
    }
  });

  test('palavra recusada fica como a pessoa escreveu', () {
    expect(_corrigir('eu Nao', ignoradas: {'nao'}), 'eu Nao');
  });

  test('palavra que depende do contexto está fora da lista', () {
    for (final ambigua in [
      'e',
      'esta',
      'da',
      'ate',
      'ai',
      'pais',
      'analise',
      'numero',
      'publico',
      'duvida',
      'negocio',
      'porem',
      'inicio',
      'copia',
      'secretaria',
    ]) {
      expect(correcoesSeguras, isNot(contains(ambigua)));
    }
    for (final MapEntry(:key, :value) in correcoesSeguras.entries) {
      expect(key, matches(RegExp(r'^[a-z]+$')));
      expect(value, isNot(key));
    }
  });
}
