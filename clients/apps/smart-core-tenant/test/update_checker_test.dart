import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:smart_core_tenant/platform/update_checker.dart';

/// Velopack de mentira: o feed "tem" ou "não tem" versão nova, e cada etapa
/// pode falhar. A instalação real (Setup → feed → update) é provada no CI
/// Windows, no job `auto-update-e2e` do release-windows.yml.
class _VelopackFalso implements VelopackGateway {
  _VelopackFalso({
    this.instalado = true,
    this.feedTemVersaoNova = false,
    this.falhaAoIniciar = false,
    this.falhaNoFeed = false,
  });

  @override
  final bool instalado;
  final bool feedTemVersaoNova;
  final bool falhaAoIniciar;
  final bool falhaNoFeed;

  final chamadas = <String>[];

  @override
  Future<void> inicializar(String feedUrl) async {
    chamadas.add('inicializar $feedUrl');
    if (falhaAoIniciar) throw Exception('dll ausente');
  }

  @override
  Future<bool> haAtualizacao() async {
    chamadas.add('haAtualizacao');
    if (falhaNoFeed) throw Exception('HTTP 502');
    return feedTemVersaoNova;
  }

  @override
  Future<String?> baixarAtualizacao() async {
    chamadas.add('consultarEBaixar');
    if (falhaNoFeed) throw Exception('HTTP 502');
    if (!feedTemVersaoNova) return null;
    if (segurarDownload != null) await segurarDownload!.future;
    return '0.2.4-beta.9';
  }

  /// Quando preenchido, o download só termina quando o teste completar.
  Completer<void>? segurarDownload;

  @override
  Future<String> versaoInstalada() async => '0.2.4-beta.3';

  @override
  Future<void> atualizarEReiniciar() async => chamadas.add('atualizar');
}

const _feed = 'https://releases.smartcoreassistant.com.br/feed/beta';

void main() {
  group('UpdateChecker', () {
    test(
      'versão nova no feed: baixa, aplica e reinicia sem perguntar',
      () async {
        final velopack = _VelopackFalso(feedTemVersaoNova: true);
        final checker = UpdateChecker(
          gateway: velopack,
          feedUrl: _feed,
          suportado: true,
        );

        expect(await checker.verificar(), ResultadoAtualizacao.atualizando);
        expect(velopack.chamadas, [
          'inicializar $_feed',
          'haAtualizacao',
          'atualizar',
        ]);
      },
    );

    test('feed sem versão nova: não atualiza', () async {
      final velopack = _VelopackFalso();
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.verificar(), ResultadoAtualizacao.emDia);
      expect(velopack.chamadas, isNot(contains('atualizar')));
    });

    test('Web (sem suporte): não toca no Velopack', () async {
      final velopack = _VelopackFalso(feedTemVersaoNova: true);
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: false,
      );

      expect(await checker.verificar(), ResultadoAtualizacao.ignorado);
      expect(velopack.chamadas, isEmpty);
    });

    test('feed vazio desliga a checagem', () async {
      final velopack = _VelopackFalso(feedTemVersaoNova: true);
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: '',
        suportado: true,
      );

      expect(await checker.verificar(), ResultadoAtualizacao.ignorado);
      expect(velopack.chamadas, isEmpty);
    });

    test('fora da instalação do Velopack: nem carrega a biblioteca', () async {
      final velopack = _VelopackFalso(
        instalado: false,
        feedTemVersaoNova: true,
      );
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.verificar(), ResultadoAtualizacao.naoInstalado);
      expect(velopack.chamadas, isEmpty);
    });

    test('falha ao iniciar não derruba o app e não consulta o feed', () async {
      final velopack = _VelopackFalso(
        falhaAoIniciar: true,
        feedTemVersaoNova: true,
      );
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.verificar(), ResultadoAtualizacao.falhou);
      expect(velopack.chamadas, ['inicializar $_feed']);
    });

    test('feed fora do ar vira falha registrada, sem exceção', () async {
      final velopack = _VelopackFalso(falhaNoFeed: true);
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.verificar(), ResultadoAtualizacao.falhou);
    });

    test('preparar inicializa uma vez só', () async {
      final velopack = _VelopackFalso();
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.preparar(), isNull);
      await checker.verificar();
      expect(
        velopack.chamadas.where((c) => c.startsWith('inicializar')),
        hasLength(1),
      );
    });
  });

  group('UpdateChecker com o app aberto', () {
    test('baixarSeHouver só baixa, não reinicia', () async {
      final velopack = _VelopackFalso(feedTemVersaoNova: true);
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.baixarSeHouver(), ResultadoAtualizacao.baixada);
      expect(checker.versaoBaixada, '0.2.4-beta.9');
      expect(velopack.chamadas, ['inicializar $_feed', 'consultarEBaixar']);
      expect(velopack.chamadas, isNot(contains('atualizar')));
    });

    test('baixarSeHouver sem versão nova não baixa', () async {
      final velopack = _VelopackFalso();
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.baixarSeHouver(), ResultadoAtualizacao.emDia);
      expect(checker.versaoBaixada, isNull);
    });

    test('aplicar chama o Velopack para aplicar e reiniciar', () async {
      final velopack = _VelopackFalso(feedTemVersaoNova: true);
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      expect(await checker.aplicar(), ResultadoAtualizacao.atualizando);
      expect(velopack.chamadas.last, 'atualizar');
    });

    test('uma operação por vez: a segunda volta emAndamento', () async {
      final velopack = _VelopackFalso(feedTemVersaoNova: true)
        ..segurarDownload = Completer<void>();
      final checker = UpdateChecker(
        gateway: velopack,
        feedUrl: _feed,
        suportado: true,
      );

      final primeira = checker.baixarSeHouver();
      await Future<void>.delayed(Duration.zero);
      expect(await checker.verificar(), ResultadoAtualizacao.emAndamento);
      expect(await checker.aplicar(), ResultadoAtualizacao.emAndamento);

      velopack.segurarDownload!.complete();
      expect(await primeira, ResultadoAtualizacao.baixada);
      expect(
        velopack.chamadas.where((c) => c == 'consultarEBaixar'),
        hasLength(1),
      );
      expect(velopack.chamadas, isNot(contains('atualizar')));

      // Solta a trava ao terminar.
      expect(await checker.aplicar(), ResultadoAtualizacao.atualizando);
    });

    test('versaoInstalada vem do Velopack', () async {
      final checker = UpdateChecker(
        gateway: _VelopackFalso(),
        feedUrl: _feed,
        suportado: true,
      );
      expect(await checker.versaoInstalada(), '0.2.4-beta.3');
    });

    test('versaoInstalada fora da instalação é null', () async {
      final checker = UpdateChecker(
        gateway: _VelopackFalso(instalado: false),
        feedUrl: _feed,
        suportado: true,
      );
      expect(await checker.versaoInstalada(), isNull);
    });
  });
}
