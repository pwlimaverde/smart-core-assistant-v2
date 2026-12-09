import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:smart_core_tenant/platform/checagem_na_bandeja.dart';
import 'package:smart_core_tenant/platform/update_checker.dart';

/// Velopack de mentira que só conta as consultas ao feed.
class _VelopackContador implements VelopackGateway {
  int consultas = 0;

  @override
  bool get instalado => true;

  @override
  Future<void> inicializar(String feedUrl) async {}

  @override
  Future<bool> haAtualizacao() async {
    consultas++;
    return false;
  }

  @override
  Future<void> atualizarEReiniciar() async {}
}

Future<int> _consultasCom(AppLifecycleState estado) async {
  final velopack = _VelopackContador();
  final checker = UpdateChecker(
    gateway: velopack,
    feedUrl: 'https://releases.smartcoreassistant.com.br/feed/beta',
    suportado: true,
  );
  final timer = agendarChecagemNaBandeja(
    checker,
    intervalo: const Duration(milliseconds: 10),
    estadoAtual: () => estado,
  );
  await Future<void>.delayed(const Duration(milliseconds: 80));
  timer.cancel();
  return velopack.consultas;
}

void main() {
  group('agendarChecagemNaBandeja', () {
    test('janela na frente: não consulta (ninguém é interrompido)', () async {
      expect(await _consultasCom(AppLifecycleState.resumed), 0);
    });

    test('janela oculta na bandeja: consulta o feed', () async {
      expect(await _consultasCom(AppLifecycleState.hidden), greaterThan(0));
    });
  });
}
