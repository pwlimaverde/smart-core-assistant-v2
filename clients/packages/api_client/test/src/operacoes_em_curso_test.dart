import 'dart:async';

import 'package:api_client/api_client.dart';
import 'package:api_client/src/interceptors/operacoes_interceptor.dart';
import 'package:api_client/testing.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/service_api.dart';

const _quieto = Duration(milliseconds: 20);

ClientMethod<String, String> _metodo() => ClientMethod<String, String>(
  '/teste/Metodo',
  (valor) => valor.codeUnits,
  String.fromCharCodes,
);

void main() {
  late OperacoesEmCurso operacoes;

  setUp(() => operacoes = OperacoesEmCurso());

  test('sem nada em curso, não espera', () async {
    expect(operacoes.livre, isTrue);
    await operacoes.aguardarLivre(quieto: const Duration(days: 1));
  });

  test('durante: conta até o fim, inclusive quando falha', () async {
    final trava = Completer<void>();
    final envio = operacoes.durante(() => trava.future);
    expect(operacoes.livre, isFalse);

    trava.completeError(StateError('rede caiu'));
    await expectLater(envio, throwsStateError);
    expect(operacoes.livre, isTrue);
  });

  test('encerrar duas vezes não desconta a operação de outro', () {
    final a = operacoes.iniciar();
    operacoes.iniciar();
    a();
    a();
    expect(operacoes.livre, isFalse);
  });

  test('aguardarLivre não cai no intervalo entre dois envios', () async {
    var liberou = false;
    final primeiro = operacoes.iniciar();
    final espera = operacoes
        .aguardarLivre(quieto: _quieto)
        .then((_) => liberou = true);

    primeiro();
    final segundo = operacoes.iniciar();
    await Future<void>.delayed(_quieto * 3);
    expect(liberou, isFalse);

    segundo();
    await espera;
    expect(liberou, isTrue);
  });

  group('OperacoesInterceptor', () {
    test('conta a chamada unária até a resposta', () async {
      final resposta = OperacoesInterceptor(operacoes).interceptUnary(
        _metodo(),
        'pedido',
        CallOptions(),
        (_, _, _) => respostaGrpc('ok'),
      );
      expect(operacoes.livre, isFalse);
      expect(await resposta, 'ok');
      await operacoes.aguardarLivre(quieto: Duration.zero);
      expect(operacoes.livre, isTrue);
    });

    test('a sugestão de escrita não segura a atualização', () {
      OperacoesInterceptor(operacoes).interceptUnary(
        ClientMethod<String, String>(
          '/smartcore.contracts.queries.AdminService/SugerirEscrita',
          (valor) => valor.codeUnits,
          String.fromCharCodes,
        ),
        'pedido',
        CallOptions(),
        (_, _, _) => respostaGrpc('ok'),
      );
      expect(operacoes.livre, isTrue);
    });

    test('a falha chega a quem chamou e encerra a contagem', () async {
      final resposta = OperacoesInterceptor(operacoes).interceptUnary(
        _metodo(),
        'pedido',
        CallOptions(),
        (_, _, _) => falhaGrpc<String>(StateError('caiu')),
      );
      await expectLater(resposta, throwsStateError);
      await operacoes.aguardarLivre(quieto: Duration.zero);
      expect(operacoes.livre, isTrue);
    });
  });
}
