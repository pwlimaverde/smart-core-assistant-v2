import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:operacional_module/src/features/atendimento/domain/errors/atendimento_errors.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/sugestao_escrita.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/sugestao_escrita_controller.dart';

import '../../support/fake_gateway.dart';

const _texto = 'os adesivo fica pronto amanha';
const _sugestao = 'Os adesivos ficam prontos amanhã.';

void main() {
  late FakeAtendimentoGateway gateway;
  late TextEditingController campo;
  late SugestaoEscritaController controller;
  var avisosEntendidos = 0;

  SugestaoEscritaController criar({bool avisoVisto = true}) {
    final u = usecasesSobre(gateway);
    return SugestaoEscritaController(
      atendimentoId: 7,
      campo: campo,
      obterUsecase: u.obterSugestao,
      definirUsecase: u.definirSugestao,
      sugerirUsecase: u.sugerirEscrita,
      avisoVisto: avisoVisto,
      aoEntenderAviso: () => avisosEntendidos++,
    );
  }

  setUp(() {
    avisosEntendidos = 0;
    campo = TextEditingController();
    gateway = FakeAtendimentoGateway()
      ..aoSugerir = (_) async =>
          const SugestaoDeEscrita(SituacaoDaSugestao.sugerida, _sugestao);
    controller = criar();
  });

  tearDown(() async {
    await controller.close();
    campo.dispose();
  });

  void digitar(String texto) {
    campo.text = texto;
    controller.aoDigitar();
  }

  /// Carrega a preferência e roda [corpo] com o relógio falso.
  void comRelogio(void Function(FakeAsync relogio) corpo) =>
      fakeAsync((relogio) {
        unawaited(controller.carregar());
        relogio.flushMicrotasks();
        corpo(relogio);
        controller.parar();
      });

  void pausa(FakeAsync relogio) => relogio.elapse(const Duration(seconds: 1));

  test('dez teclas geram um pedido só, um segundo depois da última', () {
    comRelogio((relogio) {
      for (var i = 20; i < 30; i++) {
        digitar(_texto.substring(0, i > _texto.length ? _texto.length : i));
        relogio.elapse(const Duration(milliseconds: 200));
      }
      expect(gateway.textosParaSugerir, isEmpty);
      pausa(relogio);
      expect(gateway.textosParaSugerir, [_texto]);
      expect(controller.state.fase, FaseDaSugestao.pronta);
      expect(controller.state.sugestao, _sugestao);
      expect(campo.text, _texto, reason: 'nada muda sem clique');
    });
  });

  test('texto curto, com duas palavras ou longo demais não pede', () {
    comRelogio((relogio) {
      for (final texto in ['ok, obrigado', 'duaspalavras compridas']) {
        digitar(texto);
        pausa(relogio);
      }
      digitar('palavra ' * 200);
      pausa(relogio);
      expect(gateway.textosParaSugerir, isEmpty);
    });
  });

  test('resposta de um texto que já mudou é descartada', () {
    comRelogio((relogio) {
      final primeira = Completer<SugestaoDeEscrita>();
      gateway.aoSugerir = (_) => primeira.future;
      digitar(_texto);
      pausa(relogio);
      expect(controller.state.fase, FaseDaSugestao.pedindo);

      digitar('$_texto cedo');
      primeira.complete(
        const SugestaoDeEscrita(SituacaoDaSugestao.sugerida, 'velha'),
      );
      relogio.flushMicrotasks();
      expect(controller.state.fase, FaseDaSugestao.ociosa);
      expect(controller.state.sugestao, isEmpty);
    });
  });

  test('usar troca o texto, não pede de novo, e digitar reativa', () {
    comRelogio((relogio) {
      digitar(_texto);
      pausa(relogio);
      controller.usar();
      expect(campo.text, _sugestao);
      expect(campo.selection.baseOffset, _sugestao.length);
      expect(controller.state.fase, FaseDaSugestao.usada);

      relogio.elapse(const Duration(seconds: 9));
      expect(gateway.textosParaSugerir, hasLength(1));
      expect(controller.state.fase, FaseDaSugestao.usada);
      relogio.elapse(const Duration(seconds: 1));
      expect(controller.state.fase, FaseDaSugestao.ociosa);

      digitar('$_sugestao Pode vir buscar');
      pausa(relogio);
      expect(gateway.textosParaSugerir, hasLength(2));
    });
  });

  test('desfazer devolve o texto e o cursor, e não pede de novo', () {
    comRelogio((relogio) {
      digitar(_texto);
      campo.selection = const TextSelection.collapsed(offset: 3);
      pausa(relogio);
      controller
        ..usar()
        ..desfazer();
      expect(campo.text, _texto);
      expect(campo.selection.baseOffset, 3);
      expect(controller.state.fase, FaseDaSugestao.ociosa);
      relogio.elapse(const Duration(seconds: 20));
      expect(gateway.textosParaSugerir, hasLength(1));

      // Sem o que desfazer, não mexe no campo.
      controller
        ..desfazer()
        ..usar();
      expect(campo.text, _texto);
    });
  });

  test('dispensar, enviar e nota interna interrompem', () {
    comRelogio((relogio) {
      digitar(_texto);
      pausa(relogio);
      controller.dispensar();
      relogio.elapse(const Duration(seconds: 5));
      expect(controller.state.fase, FaseDaSugestao.ociosa);
      expect(gateway.textosParaSugerir, hasLength(1));

      // Envio antes da pausa: o pedido nem sai.
      digitar('$_texto cedo');
      controller.parar();
      pausa(relogio);
      expect(gateway.textosParaSugerir, hasLength(1));

      controller.aoTrocarModo(nota: true);
      digitar('$_texto na nota');
      pausa(relogio);
      expect(gateway.textosParaSugerir, hasLength(1));
      controller.aoTrocarModo(nota: false);
      digitar('$_texto de volta');
      pausa(relogio);
      expect(gateway.textosParaSugerir, hasLength(2));
    });
  });

  test('falha, limite e texto já bom somem sem aviso', () {
    comRelogio((relogio) {
      for (final (i, responder) in <Future<SugestaoDeEscrita> Function(String)>[
        (_) async => throw StateError('rede'),
        (_) async => const SugestaoDeEscrita(SituacaoDaSugestao.limite),
        (_) async => const SugestaoDeEscrita(SituacaoDaSugestao.semMudanca),
        (_) async => const SugestaoDeEscrita(SituacaoDaSugestao.sugerida),
        (texto) async => SugestaoDeEscrita(SituacaoDaSugestao.sugerida, texto),
      ].indexed) {
        gateway.aoSugerir = responder;
        digitar('$_texto $i');
        pausa(relogio);
        expect(controller.state.fase, FaseDaSugestao.ociosa, reason: '$i');
      }
      expect(gateway.textosParaSugerir, hasLength(5));
    });
  });

  test('a empresa bloqueou com a conversa aberta: o controle some', () {
    comRelogio((relogio) {
      gateway
        ..aoSugerir = ((_) async =>
            const SugestaoDeEscrita(SituacaoDaSugestao.desligada))
        ..preferenciaDeSugestao = const PreferenciaDeSugestao(
          disponivel: false,
          ligada: false,
        );
      digitar(_texto);
      pausa(relogio);
      expect(controller.state.disponivel, isFalse);
    });
  });

  test('desligada, bloqueada ou servidor antigo não pedem', () {
    for (final preparar in <void Function()>[
      () => gateway.preferenciaDeSugestao = const PreferenciaDeSugestao(
        disponivel: true,
        ligada: false,
      ),
      () => gateway.preferenciaDeSugestao = const PreferenciaDeSugestao(
        disponivel: false,
        ligada: true,
      ),
      () => gateway.erroPreferenciaDeSugestao = StateError('UNIMPLEMENTED'),
    ]) {
      preparar();
      comRelogio((relogio) {
        digitar(_texto);
        pausa(relogio);
        expect(controller.state.ligada, isFalse);
      });
    }
    expect(gateway.textosParaSugerir, isEmpty);
  });

  test('sem conexão não pede; na volta carrega o que faltou', () {
    gateway.erroPreferenciaDeSugestao = StateError('rede');
    comRelogio((relogio) {
      expect(controller.state.disponivel, isFalse);
      controller.aoMudarConexao(conectado: false);
      gateway.erroPreferenciaDeSugestao = null;
      controller.aoMudarConexao(conectado: true);
      relogio.flushMicrotasks();
      expect(controller.state.ligada, isTrue);

      controller.aoMudarConexao(conectado: false);
      digitar(_texto);
      pausa(relogio);
      expect(gateway.textosParaSugerir, isEmpty);
    });
  });

  test('acento em composição espera a letra ficar pronta', () {
    comRelogio((relogio) {
      campo.value = const TextEditingValue(
        text: _texto,
        composing: TextRange(start: 27, end: 29),
      );
      controller.aoDigitar();
      debugDefaultTargetPlatformOverride = TargetPlatform.windows;
      pausa(relogio);
      expect(gateway.textosParaSugerir, isEmpty);

      campo.value = const TextEditingValue(text: _texto);
      pausa(relogio);
      debugDefaultTargetPlatformOverride = null;
      expect(gateway.textosParaSugerir, hasLength(1));
    });
  });

  test('primeiro uso: nada sai antes do "Entendi"', () {
    controller = criar(avisoVisto: false);
    comRelogio((relogio) {
      digitar(_texto);
      pausa(relogio);
      expect(controller.state.fase, FaseDaSugestao.aviso);
      expect(gateway.textosParaSugerir, isEmpty);

      // Digitar com o aviso aberto não o faz piscar.
      digitar('$_texto cedo');
      expect(controller.state.fase, FaseDaSugestao.aviso);

      controller.entenderAviso();
      relogio.flushMicrotasks();
      expect(avisosEntendidos, 1);
      expect(gateway.textosParaSugerir, ['$_texto cedo']);
      expect(controller.state.fase, FaseDaSugestao.pronta);

      controller.entenderAviso();
      expect(avisosEntendidos, 1);
    });
  });

  test('"Entendi" com o campo já curto só fecha o aviso', () {
    controller = criar(avisoVisto: false);
    comRelogio((relogio) {
      digitar(_texto);
      pausa(relogio);
      campo.text = 'oi';
      controller.entenderAviso();
      expect(controller.state.fase, FaseDaSugestao.ociosa);
      expect(gateway.textosParaSugerir, isEmpty);
    });
  });

  test('ligar e desligar: nesta conversa e em todas', () {
    gateway.preferenciaDeSugestao = const PreferenciaDeSugestao(
      disponivel: true,
      ligada: false,
    );
    comRelogio((relogio) {
      campo.text = _texto;
      unawaited(controller.definir(ligada: true));
      relogio.flushMicrotasks();
      expect(
        controller.state.preferencia?.origem,
        OrigemDaPreferencia.conversa,
      );
      // Vale para o texto que já estava no campo.
      pausa(relogio);
      expect(controller.state.fase, FaseDaSugestao.pronta);

      unawaited(controller.definir(ligada: false, todas: true));
      relogio.flushMicrotasks();
      expect(controller.state.ligada, isFalse);
      expect(controller.state.fase, FaseDaSugestao.ociosa);
      expect(controller.state.preferencia?.origem, OrigemDaPreferencia.usuario);
      expect(gateway.preferenciasDefinidas, [(7, true), (null, false)]);
    });
  });

  test(
    'falha ao trocar a preferência volta como erro e não muda nada',
    () async {
      await controller.carregar();
      gateway.erroPreferenciaDeSugestao = StateError('rede');
      final erro = await controller.definir(ligada: false);
      expect(erro, isA<SugestaoEscritaError>());
      expect(controller.state.ligada, isTrue);
    },
  );
}
