import 'package:flutter_test/flutter_test.dart';
import 'package:login_module/login_module.dart' show extrairCodigo;

/// O código do convite e o da redefinição de senha chegam por e-mail e são
/// colados no app Windows (a web do tenant está fechada e o app não abre
/// links).
void main() {
  test('código puro passa como veio, sem as bordas', () {
    expect(extrairCodigo('  abc123  '), 'abc123');
  });

  test('quebra de linha do cliente de e-mail some', () {
    expect(extrairCodigo('abc\n123 456'), 'abc123456');
  });

  test('link antigo colado inteiro vale pelo token', () {
    expect(
      extrairCodigo(
        'https://smartcoreassistant.com.br/v2/tenant/aceitar-convite?token=f00d',
      ),
      'f00d',
    );
  });

  test('link antigo quebrado em linhas ainda rende o token inteiro', () {
    expect(
      extrairCodigo(
        'https://smartcoreassistant.com.br/v2/tenant/aceitar-convite'
        '?token=f00d\nbeef',
      ),
      'f00dbeef',
    );
  });

  test('vazio continua vazio', () {
    expect(extrairCodigo('   '), '');
  });
}
