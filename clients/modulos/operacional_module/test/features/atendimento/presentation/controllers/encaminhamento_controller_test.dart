import 'dart:async';

import 'package:api_client/api_client.dart' show GrpcError;
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_evento.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/encaminhamento.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/mensagem_thread.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/midia_mensagem.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/encaminhamento_controller.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/vigia_de_encaminhamento.dart';

import '../../support/fake_gateway.dart';

DestinoDeEncaminhamento _destino(int id) =>
    DestinoDeEncaminhamento(atendimentoId: id, nome: 'Contato $id');

void main() {
  late FakeAtendimentoGateway gateway;
  late List<ResultadoDoEncaminhamento> aceitos;
  late EncaminhamentoController controller;

  setUp(() {
    gateway = FakeAtendimentoGateway();
    aceitos = [];
    var id = 0;
    final u = usecasesSobre(gateway);
    controller = EncaminhamentoController(
      mensagemIds: const [9],
      listarUsecase: u.destinos,
      encaminharUsecase: u.encaminhar,
      aoAceitar: aceitos.addAll,
      novoId: () => 'acao-${++id}',
    );
  });
  tearDown(() => controller.close());

  group('busca', () {
    test('espera a digitação parar e manda só o último texto', () {
      fakeAsync((relogio) {
        controller
          ..buscar('m')
          ..buscar('ma')
          ..buscar(' maria ');
        relogio.elapse(const Duration(milliseconds: 349));
        expect(gateway.buscasDeDestinos, isEmpty);
        relogio.elapse(const Duration(milliseconds: 1));
        expect(gateway.buscasDeDestinos, ['maria']);
      });
    });

    test('resposta atrasada de uma busca anterior é descartada', () {
      fakeAsync((relogio) {
        final lenta = Completer<List<DestinoDeEncaminhamento>>();
        gateway.destinos = (busca) =>
            busca.isEmpty ? lenta.future : Future.value([_destino(2)]);
        unawaited(controller.carregar());
        relogio.flushMicrotasks();
        controller.buscar('maria');
        relogio.elapse(EncaminhamentoController.esperaDaBusca);
        expect(controller.state.destinos, [_destino(2)]);

        lenta.complete([_destino(1)]);
        relogio.flushMicrotasks();
        expect(controller.state.destinos, [_destino(2)]);
        expect(controller.state.buscando, isFalse);
      });
    });

    test('recusa do servidor chega com o texto dele', () async {
      gateway.erroDestinos = GrpcError.invalidArgument(
        'O arquivo não está mais disponível',
      );
      await controller.carregar();
      expect(
        controller.state.erroDaBusca,
        'O arquivo não está mais disponível',
      );
    });
  });

  test('a escolha sobrevive à busca e trava em cinco', () async {
    for (var id = 1; id <= 6; id++) {
      controller.alternar(_destino(id));
    }
    expect(controller.state.marcados, hasLength(5));
    expect(controller.state.noLimite, isTrue);

    gateway.destinos = (_) async => [_destino(9)];
    await controller.carregar();
    expect(controller.state.marcados, hasLength(5));

    controller.alternar(_destino(1));
    expect(controller.state.marcados.first, _destino(2));
  });

  group('envio', () {
    test('clique duplo gera um pedido', () async {
      controller.alternar(_destino(1));
      await Future.wait([
        controller.encaminhar('oi'),
        controller.encaminhar('oi'),
      ]);
      expect(gateway.encaminhamentos, hasLength(1));
      expect(controller.state.concluido, isTrue);
      expect(aceitos.single.mensagemIds, [101]);
    });

    test('falha mantém a escolha e a nova tentativa reusa o id', () async {
      controller.alternar(_destino(1));
      gateway.erroEncaminhar = GrpcError.unavailable();
      await controller.encaminhar('oi');
      expect(controller.state.marcados, [_destino(1)]);
      expect(controller.state.erroDoEnvio, isNotNull);

      gateway.erroEncaminhar = null;
      await controller.encaminhar('oi');
      expect(gateway.encaminhamentos.map((p) => p.actionId), [
        'acao-1',
        'acao-1',
      ]);
    });

    test(
      'mudar a escolha ou a legenda depois da falha é outro pedido',
      () async {
        controller.alternar(_destino(1));
        gateway.erroEncaminhar = GrpcError.unavailable();
        await controller.encaminhar('oi');
        await controller.encaminhar('outra');
        controller.alternar(_destino(2));
        await controller.encaminhar('outra');
        expect(gateway.encaminhamentos.map((p) => p.actionId), [
          'acao-1',
          'acao-2',
          'acao-3',
        ]);
      },
    );

    test('parcial deixa só os recusados e reenviar usa outro id', () async {
      controller
        ..alternar(_destino(1))
        ..alternar(_destino(2));
      gateway.aoEncaminhar = (p) async => [
        const ResultadoDoEncaminhamento(
          atendimentoId: 1,
          aceito: true,
          mensagemIds: [71],
        ),
        const ResultadoDoEncaminhamento(
          atendimentoId: 2,
          aceito: false,
          motivo: 'O atendimento já foi encerrado',
        ),
      ];
      await controller.encaminhar('');
      expect(controller.state.concluido, isFalse);
      expect(controller.state.marcados, [_destino(2)]);
      expect(controller.state.recusados, {2: 'O atendimento já foi encerrado'});
      expect(aceitos.single.atendimentoId, 1);

      gateway.aoEncaminhar = null;
      await controller.encaminhar('');
      expect(gateway.encaminhamentos.last.atendimentoIds, [2]);
      expect(gateway.encaminhamentos.last.actionId, 'acao-2');
      expect(controller.state.concluido, isTrue);
      expect(controller.state.aceitos, 2);
    });
  });

  group('VigiaDeEncaminhamento', () {
    AtendimentoEvento status(int mensagemId, String status) =>
        AtendimentoEvento(
          tipo: 'mensagem.status_atualizado',
          tenantId: 't',
          payload: {'mensagem_id': mensagemId, 'status': status},
        );

    test('avisa só a falha do lote e para quando todos têm desfecho', () {
      fakeAsync((relogio) {
        final falhas = <int>[];
        VigiaDeEncaminhamento(
          eventos: usecasesSobre(gateway).eventos,
          aceitos: const [
            ResultadoDoEncaminhamento(
              atendimentoId: 1,
              aceito: true,
              mensagemIds: [71],
            ),
            ResultadoDoEncaminhamento(
              atendimentoId: 2,
              aceito: true,
              mensagemIds: [72],
            ),
          ],
          aoFalhar: falhas.add,
        ).iniciar();
        relogio.flushMicrotasks();
        gateway.eventos
          ..add(status(5, 'failed'))
          ..add(status(71, 'sent'))
          ..add(status(72, 'failed'));
        relogio.flushMicrotasks();
        expect(falhas, [2]);
        expect(gateway.eventos.hasListener, isFalse);
      });
    });

    test('várias falhas na mesma conversa dão um aviso só', () {
      fakeAsync((relogio) {
        final falhas = <int>[];
        VigiaDeEncaminhamento(
          eventos: usecasesSobre(gateway).eventos,
          aceitos: const [
            ResultadoDoEncaminhamento(
              atendimentoId: 1,
              aceito: true,
              mensagemIds: [71, 72, 73],
            ),
            ResultadoDoEncaminhamento(
              atendimentoId: 2,
              aceito: true,
              mensagemIds: [81],
            ),
          ],
          aoFalhar: falhas.add,
        ).iniciar();
        relogio.flushMicrotasks();
        gateway.eventos
          ..add(status(71, 'sent'))
          ..add(status(72, 'failed'))
          ..add(status(73, 'failed'));
        relogio.flushMicrotasks();
        expect(falhas, [1]);
        expect(gateway.eventos.hasListener, isTrue);

        // A outra conversa ainda é acompanhada, pelo tempo do lote inteiro.
        relogio.elapse(VigiaDeEncaminhamento.duracao);
        expect(gateway.eventos.hasListener, isTrue);
        relogio.elapse(VigiaDeEncaminhamento.porMensagem * 3);
        expect(gateway.eventos.hasListener, isFalse);
      });
    });

    test('desiste depois de três minutos', () {
      fakeAsync((relogio) {
        VigiaDeEncaminhamento(
          eventos: usecasesSobre(gateway).eventos,
          aceitos: const [
            ResultadoDoEncaminhamento(
              atendimentoId: 1,
              aceito: true,
              mensagemIds: [71],
            ),
          ],
          aoFalhar: (_) => fail('não houve falha'),
        ).iniciar();
        relogio.elapse(VigiaDeEncaminhamento.duracao);
        expect(gateway.eventos.hasListener, isFalse);
      });
    });
  });

  test('só texto ou mídia viva, já no servidor, pode ser encaminhado', () {
    MensagemThread com({
      int id = 1,
      String tipo = 'imageMessage',
      String url = 'https://x/1',
      String mimetype = 'image/png',
    }) => MensagemThread(
      id: id,
      atendimentoId: 1,
      tipo: tipo,
      conteudo: '',
      remetente: 'atendente',
      timestamp: DateTime(2026),
      statusEnvio: 'sent',
      midia: MidiaMensagem(
        tipo: TipoMidia.imagem,
        urlAssinada: url,
        mimetype: mimetype,
        nomeArquivo: 'a.png',
        tamanhoBytes: 1,
      ),
    );
    expect(com().podeEncaminhar, isTrue);
    expect(com(id: -1).podeEncaminhar, isFalse);
    expect(com(url: '').podeEncaminhar, isFalse);
    expect(com(tipo: 'sticker').podeEncaminhar, isFalse);
    expect(com(mimetype: 'image/gif').podeEncaminhar, isFalse);
    expect(com(mimetype: 'video/quicktime').podeEncaminhar, isFalse);
    expect(com(mimetype: 'audio/ogg; codecs=opus').podeEncaminhar, isTrue);

    MensagemThread texto(String tipo, String conteudo, {int id = 1}) =>
        MensagemThread(
          id: id,
          atendimentoId: 1,
          tipo: tipo,
          conteudo: conteudo,
          remetente: 'contato',
          timestamp: DateTime(2026),
          statusEnvio: 'sent',
        );
    expect(texto('texto', 'oi').podeEncaminhar, isTrue);
    expect(texto('extendedTextMessage', 'oi').podeEncaminhar, isTrue);
    expect(texto('texto', '  ').podeEncaminhar, isFalse);
    expect(texto('texto', 'oi', id: -1).podeEncaminhar, isFalse);
    expect(texto('enquete', 'oi').podeEncaminhar, isFalse);
    // Mídia que expirou chega sem anexo.
    expect(texto('imageMessage', 'foto.jpg').podeEncaminhar, isFalse);
  });
}
