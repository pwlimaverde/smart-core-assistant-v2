import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_evento.dart';
import 'package:operacional_module/src/features/atendimento/domain/streams/atendimento_evento_stream.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/assinatura_realtime.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/chat_state.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/vigia_de_retomada.dart';

/// Fonte que conta as aberturas e entrega um controller novo a cada uma.
final class _Fonte implements AtendimentoEventoStream {
  int aberturas = 0;
  StreamController<AtendimentoEvento> atual =
      StreamController<AtendimentoEvento>();

  @override
  Stream<AtendimentoEvento> abrir() {
    aberturas++;
    atual = StreamController<AtendimentoEvento>();
    return atual.stream;
  }
}

AtendimentoEvento _controle(String tipo) => AtendimentoEvento(
  tipo: tipo,
  tenantId: 't',
  payload: const {'intervalo_s': 25},
);

void main() {
  group('VigiaDeRetomada', () {
    test('salto do relógio vira um aviso de retomada', () {
      fakeAsync((async) {
        var relogio = DateTime(2026, 12, 9, 11);
        final vigia = VigiaDeRetomada(agora: () => relogio);
        var avisos = 0;
        final sub = vigia.retomadas.listen((_) => avisos++);

        // Relógio andando junto com o processo: nada a avisar.
        for (var i = 0; i < 12; i++) {
          relogio = relogio.add(const Duration(seconds: 5));
          async.elapse(const Duration(seconds: 5));
        }
        expect(avisos, 0);

        // Suspensão: o relógio de parede andou 9 h, o processo não.
        relogio = relogio.add(const Duration(hours: 9));
        async.elapse(const Duration(seconds: 5));
        expect(avisos, 1);

        // De volta ao ritmo normal, sem aviso repetido.
        relogio = relogio.add(const Duration(seconds: 5));
        async.elapse(const Duration(seconds: 5));
        expect(avisos, 1);

        sub.cancel();
        async.flushMicrotasks();
      });
    });

    test('relógio que volta (acerto de hora) não conta como retomada', () {
      fakeAsync((async) {
        var relogio = DateTime(2026, 12, 9, 11);
        final vigia = VigiaDeRetomada(agora: () => relogio);
        var avisos = 0;
        final sub = vigia.retomadas.listen((_) => avisos++);

        relogio = relogio.subtract(const Duration(hours: 1));
        async.elapse(const Duration(seconds: 5));
        expect(avisos, 0);

        sub.cancel();
        async.flushMicrotasks();
      });
    });

    test('sem ninguém escutando, nenhum timer fica correndo', () {
      fakeAsync((async) {
        final vigia = VigiaDeRetomada();
        final sub = vigia.retomadas.listen((_) {});
        expect(async.periodicTimerCount, 1);

        sub.cancel();
        async.flushMicrotasks();
        expect(async.periodicTimerCount, 0);
      });
    });
  });

  group('AssinaturaRealtime na retomada', () {
    test('reabre o stream na hora, sem esperar o vigia de silêncio, e '
        'recarrega na primeira notícia do servidor', () {
      fakeAsync((async) {
        final fonte = _Fonte();
        final retomadas = StreamController<void>.broadcast();
        final status = <ChatConnectionStatus>[];
        var recargas = 0;
        final assinatura = AssinaturaRealtime(
          fonte: fonte,
          aoReceber: (_) {},
          aoMudarStatus: status.add,
          aoReconectar: () => recargas++,
          retomadas: retomadas.stream,
        );

        assinatura.abrir();
        fonte.atual.add(_controle(AtendimentoEvento.tipoConectado));
        async.flushMicrotasks();
        expect(fonte.aberturas, 1);

        // Volta da suspensão: a conexão morreu calada (sem erro nem fim).
        retomadas.add(null);
        async.flushMicrotasks();
        expect(fonte.aberturas, 2, reason: 'reabre na hora');
        expect(status.last, ChatConnectionStatus.conectando);
        expect(recargas, 0, reason: 'ainda sem servidor');

        fonte.atual.add(_controle(AtendimentoEvento.tipoConectado));
        async.flushMicrotasks();
        expect(recargas, 1, reason: 'o que chegou na suspensão não veio');
        expect(status.last, ChatConnectionStatus.conectado);

        assinatura.encerrar();
        retomadas.close();
        async.flushMicrotasks();
      });
    });

    test('retomada durante o backoff não espera a próxima tentativa', () {
      fakeAsync((async) {
        final fonte = _Fonte();
        final retomadas = StreamController<void>.broadcast();
        final assinatura = AssinaturaRealtime(
          fonte: fonte,
          aoReceber: (_) {},
          retomadas: retomadas.stream,
        );

        assinatura.abrir();
        // Várias quedas seguidas: o backoff já está em dezenas de segundos.
        for (var i = 0; i < 5; i++) {
          fonte.atual.addError(Exception('caiu'));
          async.elapse(const Duration(seconds: 40));
        }
        fonte.atual.addError(Exception('caiu'));
        async.flushMicrotasks();
        final antes = fonte.aberturas;

        retomadas.add(null);
        async.flushMicrotasks();
        expect(fonte.aberturas, antes + 1);

        // O backoff recomeça do início: uma nova queda espera ~1 s.
        fonte.atual.addError(Exception('rede ainda subindo'));
        async.elapse(const Duration(milliseconds: 1300));
        expect(fonte.aberturas, antes + 2);

        assinatura.encerrar();
        retomadas.close();
        async.flushMicrotasks();
      });
    });

    test('encerrada, ignora a retomada e larga a escuta', () {
      fakeAsync((async) {
        final fonte = _Fonte();
        final retomadas = StreamController<void>.broadcast();
        final assinatura = AssinaturaRealtime(
          fonte: fonte,
          aoReceber: (_) {},
          retomadas: retomadas.stream,
        );

        assinatura.abrir();
        async.flushMicrotasks();
        expect(retomadas.hasListener, isTrue);

        assinatura.encerrar();
        async.flushMicrotasks();
        expect(retomadas.hasListener, isFalse);

        retomadas.add(null);
        async.flushMicrotasks();
        expect(fonte.aberturas, 1);
        retomadas.close();
        async.flushMicrotasks();
      });
    });
  });
}
