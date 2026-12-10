import 'dart:math';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:smart_core_tenant/platform/update_checker.dart';
import 'package:smart_core_tenant/platform/vigia_de_versao.dart';

/// Velopack de mentira: o feed "tem" ou "não tem" versão nova e registra as
/// chamadas. A instalação real (Setup → feed → update com o app aberto) é
/// provada no CI Windows, no release-windows.yml.
class _VelopackFalso implements VelopackGateway {
  bool feedTemVersaoNova = false;
  bool falhaNoDownload = false;
  final chamadas = <String>[];

  @override
  bool get instalado => true;

  @override
  Future<void> inicializar(String feedUrl) async {}

  @override
  Future<bool> haAtualizacao() async => feedTemVersaoNova;

  @override
  Future<String?> baixarAtualizacao() async {
    chamadas.add('consultarFeed');
    if (!feedTemVersaoNova) return null;
    chamadas.add('baixar');
    if (falhaNoDownload) throw Exception('rede caiu');
    return '0.2.4-beta.9';
  }

  @override
  Future<String> versaoInstalada() async => '0.2.4-beta.3';

  @override
  Future<void> atualizarEReiniciar() async => chamadas.add('atualizar');
}

class _Cenario {
  _Cenario({
    this.publicada,
    this.janela = AppLifecycleState.resumed,
    bool aplicarSemPerguntar = false,
  }) {
    vigia = VigiaDeVersao(
      checker: UpdateChecker(
        gateway: velopack,
        feedUrl: 'https://releases.smartcoreassistant.com.br/feed/beta',
        suportado: true,
      ),
      consultarVersao: () async {
        consultas++;
        return publicada;
      },
      versaoLocal: '0.2.4-beta.3',
      ajustes: AjustesDoVigia(aplicarSemPerguntar: aplicarSemPerguntar),
      tiquesAteConsultarOFeed: 3,
      naBandeja: () async => janela == AppLifecycleState.hidden,
      sorteio: Random(1),
    );
  }

  final velopack = _VelopackFalso();
  late final VigiaDeVersao vigia;
  String? publicada;
  AppLifecycleState janela;
  int consultas = 0;

  int get downloads => velopack.chamadas.where((c) => c == 'baixar').length;
  int get aplicacoes => velopack.chamadas.where((c) => c == 'atualizar').length;
}

void main() {
  group('VigiaDeVersao — servidor responde', () {
    test('mesma versão do binário: não toca no Velopack', () async {
      final c = _Cenario(publicada: '0.2.4-beta.3');
      await c.vigia.tique();
      await c.vigia.tique();
      expect(c.consultas, 2);
      expect(c.velopack.chamadas, isEmpty);
      expect(c.vigia.estado, EstadoDaAtualizacao.ocioso);
    });

    test('versão nova com a janela à vista: baixa e mostra a faixa, '
        'sem reiniciar', () async {
      final c = _Cenario(publicada: '0.2.4-beta.4')
        ..velopack.feedTemVersaoNova = true;
      await c.vigia.tique();

      expect(c.downloads, 1);
      expect(c.aplicacoes, 0);
      expect(c.vigia.estado, EstadoDaAtualizacao.pronta);
      expect(c.vigia.versaoPronta, '0.2.4-beta.4');
      expect(c.vigia.faixaVisivel, isTrue);
    });

    test(
      'versão nova com a janela oculta na bandeja: aplica na hora',
      () async {
        final c = _Cenario(
          publicada: '0.2.4-beta.4',
          janela: AppLifecycleState.hidden,
        )..velopack.feedTemVersaoNova = true;
        await c.vigia.tique();

        expect(c.downloads, 1);
        expect(c.aplicacoes, 1);
      },
    );

    test('política "imediato" aplica mesmo com a janela à vista', () async {
      final c = _Cenario(publicada: '0.2.4-beta.4', aplicarSemPerguntar: true)
        ..velopack.feedTemVersaoNova = true;
      await c.vigia.tique();
      expect(c.aplicacoes, 1);
    });

    test(
      '"Reiniciar agora" aplica; "Depois" esconde e aplica ao ocultar',
      () async {
        final c = _Cenario(publicada: '0.2.4-beta.4')
          ..velopack.feedTemVersaoNova = true;
        await c.vigia.tique();

        c.vigia.depois();
        expect(c.vigia.faixaVisivel, isFalse);

        // À vista, os tiques seguintes não reiniciam nem baixam de novo.
        await c.vigia.tique();
        expect(c.aplicacoes, 0);
        expect(c.downloads, 1);

        // Foi para a bandeja: o próximo tique aplica.
        c.janela = AppLifecycleState.hidden;
        await c.vigia.tique();
        expect(c.aplicacoes, 1);
      },
    );

    test('"Reiniciar agora" chama a aplicação', () async {
      final c = _Cenario(publicada: '0.2.4-beta.4')
        ..velopack.feedTemVersaoNova = true;
      await c.vigia.tique();
      await c.vigia.reiniciarAgora();
      expect(c.aplicacoes, 1);
    });

    test('a mesma versão anunciada não é baixada duas vezes', () async {
      final c = _Cenario(publicada: '0.2.4-beta.4');
      // O Velopack diz que não é mais nova (ex.: republicação).
      await c.vigia.tique();
      await c.vigia.tique();
      await c.vigia.tique();
      expect(
        c.velopack.chamadas.where((x) => x == 'consultarFeed'),
        hasLength(1),
      );

      // Versão diferente: pergunta de novo.
      c.publicada = '0.2.4-beta.5';
      await c.vigia.tique();
      expect(
        c.velopack.chamadas.where((x) => x == 'consultarFeed'),
        hasLength(2),
      );
    });

    test('falha no download espera antes de tentar de novo', () async {
      final c = _Cenario(publicada: '0.2.4-beta.4')
        ..velopack.feedTemVersaoNova = true
        ..velopack.falhaNoDownload = true;
      await c.vigia.tique(); // falha → espera 1 tique
      expect(c.downloads, 1);
      expect(c.vigia.estado, EstadoDaAtualizacao.ocioso);

      await c.vigia.tique(); // esperando
      expect(c.downloads, 1);

      c.velopack.falhaNoDownload = false;
      await c.vigia.tique();
      expect(c.downloads, 2);
      expect(c.vigia.estado, EstadoDaAtualizacao.pronta);
    });
  });

  group('VigiaDeVersao — servidor sem resposta', () {
    test('consulta o feed direto a cada N tiques', () async {
      final c = _Cenario()..velopack.feedTemVersaoNova = false;
      for (var i = 0; i < 6; i++) {
        await c.vigia.tique();
      }
      // N = 3 no cenário: 6 tiques, 2 consultas ao feed.
      expect(
        c.velopack.chamadas.where((x) => x == 'consultarFeed'),
        hasLength(2),
      );
    });

    test('pelo feed, versão nova também baixa e fica pronta', () async {
      final c = _Cenario()..velopack.feedTemVersaoNova = true;
      for (var i = 0; i < 3; i++) {
        await c.vigia.tique();
      }
      expect(c.vigia.estado, EstadoDaAtualizacao.pronta);
      // Sem o servidor, a versão é a que o Velopack baixou.
      expect(c.vigia.versaoPronta, '0.2.4-beta.9');
    });

    test('resposta vazia conta como sem resposta', () async {
      final c = _Cenario(publicada: '  ');
      await c.vigia.tique();
      expect(c.velopack.chamadas, isEmpty);
    });
  });

  group('canalDoFeed', () {
    test('lê o canal do fim da URL', () {
      expect(
        canalDoFeed('https://releases.smartcoreassistant.com.br/feed/beta'),
        'beta',
      );
      expect(canalDoFeed('https://x/feed/stable/'), 'stable');
      expect(canalDoFeed('http://127.0.0.1:8765'), '');
      expect(canalDoFeed(''), '');
    });
  });
}
