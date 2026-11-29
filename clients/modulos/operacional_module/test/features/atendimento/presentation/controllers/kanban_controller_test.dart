import 'package:api_client/api_client.dart' show GrpcError;
import 'package:bloc_test/bloc_test.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:operacional_module/src/features/atendimento/data/datasources/atendimento_datasources.dart';
import 'package:operacional_module/src/features/atendimento/data/repositories/atendimento_repositories.dart';
import 'package:operacional_module/src/features/atendimento/domain/errors/atendimento_errors.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_evento.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_resumo.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/quadro.dart';
import 'package:operacional_module/src/features/atendimento/domain/usecases/atendimento_usecases.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/kanban_controller.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/kanban_state.dart';
import 'package:presentation_module/presentation_module.dart';

import '../../support/fake_gateway.dart';

/// Monta o controller sobre a cadeia real (datasource + repositório + usecase),
/// trocando só o gateway de plataforma.
KanbanController _controller(
  FakeAtendimentoGateway gateway, {
  bool comStream = false,
  int? usuarioAtual,
  DateTime Function()? agora,
}) {
  // Todo controller de teste comeca com um quadro montado: e o estado normal
  // de quem opera, e sem colunas o arrasto nao teria destino.
  gateway.colunas = gateway.colunas.isEmpty
      ? colunasDeTeste()
      : gateway.colunas;
  gateway.fluxos = gateway.fluxos.isEmpty ? fluxosDeTeste() : gateway.fluxos;
  final u = usecasesSobre(gateway);
  return KanbanController(
    listUsecase: u.list,
    moveUsecase: u.move,
    fluxosUsecase: u.fluxos,
    colunasUsecase: u.colunas,
    statusUsecase: u.status,
    eventos: comStream ? u.eventos : null,
    usuarioAtual: () => usuarioAtual,
    atribuirUsecase: u.atribuir,
    prioridadeUsecase: u.prioridade,
    transferirUsecase: u.transferir,
    exportarUsecase: u.exportar,
    agora: agora,
    revisadoUsecase: MarcarRevisadoUsecase(
      repository: MarcarRevisadoRepository(
        datasource: MarcarRevisadoDatasource(gateway: gateway),
      ),
    ),
  );
}

void main() {
  group('carregar', () {
    blocTest<KanbanController, ViewState<KanbanViewModel>>(
      'sucesso: emite [Loading, Success] agrupando por etapa',
      build: () => _controller(
        FakeAtendimentoGateway(
          fila: [
            atendimentoDeTeste(id: 1, etapaAtualId: 10),
            atendimentoDeTeste(id: 2, etapaAtualId: 20),
          ],
        ),
      ),
      act: (c) => c.carregar(),
      expect: () => [
        isA<LoadingState<KanbanViewModel>>(),
        isA<SuccessState<KanbanViewModel>>().having(
          (s) => s.data.porEtapa.keys,
          'etapas',
          containsAll([10, 20]),
        ),
      ],
    );

    blocTest<KanbanController, ViewState<KanbanViewModel>>(
      'erro do backend: emite [Loading, Error] com o erro da operação',
      build: () => _controller(
        FakeAtendimentoGateway()..erroList = GrpcError.unavailable('offline'),
      ),
      act: (c) => c.carregar(),
      expect: () => [
        isA<LoadingState<KanbanViewModel>>(),
        isA<ErrorState<KanbanViewModel>>().having(
          (s) => s.error,
          'erro',
          isA<ListAtendimentosIndisponivel>(),
        ),
      ],
    );

    blocTest<KanbanController, ViewState<KanbanViewModel>>(
      'fila vazia é sucesso, não erro',
      build: () => _controller(FakeAtendimentoGateway()),
      act: (c) => c.carregar(),
      expect: () => [
        isA<LoadingState<KanbanViewModel>>(),
        isA<SuccessState<KanbanViewModel>>(),
      ],
    );
  });

  group('moverCard', () {
    test('sucesso move o card da coluna de origem para a de destino', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway);
      await controller.carregar();

      final erro = await controller.moverCard(
        atendimentoId: 1,
        etapaOrigemId: 10,
        etapaDestinoId: 20,
      );

      expect(erro, isNull);
      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.porEtapa[10], isEmpty);
      expect(estado.data.porEtapa[20]?.single.id, 1);
      await controller.close();
    });

    test('RBAC de fluxo negado reverte o movimento otimista', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      )..erroMove = GrpcError.permissionDenied('flow_permissions');
      final controller = _controller(gateway);
      await controller.carregar();

      final erro = await controller.moverCard(
        atendimentoId: 1,
        etapaOrigemId: 10,
        etapaDestinoId: 20,
      );

      expect(erro, isA<MoveEtapaAcessoNegado>());
      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.porEtapa[10]?.single.id, 1, reason: 'voltou à origem');
      expect(estado.data.porEtapa[20], isEmpty);
      await controller.close();
    });

    test('transição inválida também reverte, com erro de validação', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      )..erroMove = GrpcError.failedPrecondition('etapa nao sucessora');
      final controller = _controller(gateway);
      await controller.carregar();

      final erro = await controller.moverCard(
        atendimentoId: 1,
        etapaOrigemId: 10,
        etapaDestinoId: 20,
      );

      expect(erro, isA<MoveEtapaMovimentoInvalido>());
      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.porEtapa[10]?.single.id, 1);
      await controller.close();
    });

    test('sem estado carregado, mover é no-op', () async {
      final controller = _controller(FakeAtendimentoGateway());

      final erro = await controller.moverCard(
        atendimentoId: 1,
        etapaOrigemId: 10,
        etapaDestinoId: 20,
      );

      expect(erro, isNull);
      expect(controller.state, isA<InitialState<KanbanViewModel>>());
      await controller.close();
    });

    test('card inexistente na coluna de origem é no-op', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway);
      await controller.carregar();

      final erro = await controller.moverCard(
        atendimentoId: 999,
        etapaOrigemId: 10,
        etapaDestinoId: 20,
      );

      expect(erro, isNull);
      expect(gateway.chamadasMove, 0, reason: 'nem chega ao servidor');
      await controller.close();
    });
  });

  group('stream realtime', () {
    test('evento recarrega a fila depois do debounce', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway, comStream: true);
      await controller.carregar();
      final antes = gateway.chamadasList;

      gateway.eventos.add(
        const AtendimentoEvento(
          tipo: 'kanban.movido',
          tenantId: 'tenant-1',
          payload: {'atendimento_id': 1},
        ),
      );
      await Future<void>.delayed(const Duration(milliseconds: 500));

      expect(gateway.chamadasList, greaterThan(antes));
      await controller.close();
    });

    test(
      'conversa atribuída a quem está logado gera aviso; a do colega não',
      () async {
        // B5: o quadro recarrega para todos, mas o aviso é só de quem recebeu.
        final gateway = FakeAtendimentoGateway(
          fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
        );
        final controller = _controller(
          gateway,
          comStream: true,
          usuarioAtual: 17,
        );
        final avisos = <AtribuicaoRecebida>[];
        final sub = controller.atribuicoes.listen(avisos.add);

        AtendimentoEvento atribuido(int usuario, int atendimento) =>
            AtendimentoEvento(
              tipo: 'atendimento.atribuido',
              tenantId: 'tenant-1',
              payload: {
                'atendimento_id': atendimento,
                'usuario_id': usuario,
                'fluxo_nome': 'Financeiro',
              },
            );
        gateway.eventos
          ..add(atribuido(17, 5))
          ..add(atribuido(99, 6));
        await Future<void>.delayed(const Duration(milliseconds: 50));

        expect(avisos, hasLength(1));
        expect(avisos.single.atendimentoId, 5);
        expect(avisos.single.fluxo, 'Financeiro');
        await sub.cancel();
        await controller.close();
      },
    );

    test('sem usuário conhecido, nenhum aviso', () async {
      final gateway = FakeAtendimentoGateway();
      final controller = _controller(gateway, comStream: true);
      final avisos = <AtribuicaoRecebida>[];
      final sub = controller.atribuicoes.listen(avisos.add);
      gateway.eventos.add(
        const AtendimentoEvento(
          tipo: 'atendimento.atribuido',
          tenantId: 'tenant-1',
          payload: {'atendimento_id': 5, 'usuario_id': 17},
        ),
      );
      await Future<void>.delayed(const Duration(milliseconds: 50));

      expect(avisos, isEmpty);
      await sub.cancel();
      await controller.close();
    });

    test('rajada de eventos vira um único recarregamento', () async {
      // É para isso que o debounce existe: cinco eventos em sequência não podem
      // virar cinco RPCs.
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway, comStream: true);
      await controller.carregar();
      final antes = gateway.chamadasList;

      for (var i = 0; i < 5; i++) {
        gateway.eventos.add(
          const AtendimentoEvento(
            tipo: 'mensagem.recebida',
            tenantId: 'tenant-1',
            payload: {},
          ),
        );
      }
      await Future<void>.delayed(const Duration(milliseconds: 500));

      expect(gateway.chamadasList - antes, 1);
      await controller.close();
    });

    test('confirmação e batimento do stream não recarregam o quadro', () async {
      // Sem o filtro, cada batimento (25 s) virava um ListAtendimentos.
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway, comStream: true);
      await controller.carregar();
      final antes = gateway.chamadasList;

      gateway.eventos
        ..add(
          const AtendimentoEvento(
            tipo: AtendimentoEvento.tipoConectado,
            tenantId: 'tenant-1',
            payload: {'intervalo_s': 25},
          ),
        )
        ..add(
          const AtendimentoEvento(
            tipo: AtendimentoEvento.tipoPing,
            tenantId: 'tenant-1',
            payload: {'intervalo_s': 25},
          ),
        );
      await Future<void>.delayed(const Duration(milliseconds: 500));

      expect(gateway.chamadasList, antes);
      await controller.close();
    });

    test('queda do stream reconecta e recarrega o quadro na volta', () async {
      // Antes o quadro parava de se atualizar na primeira queda.
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway, comStream: true);
      await controller.carregar();
      expect(gateway.aberturasDoStream, 1);
      final antes = gateway.chamadasList;

      gateway.eventos.addError(GrpcError.unavailable('stream caiu'));
      // Backoff da 1ª tentativa: até 1,2 s.
      await Future<void>.delayed(const Duration(milliseconds: 1400));
      expect(gateway.aberturasDoStream, 2);

      gateway.eventos.add(
        const AtendimentoEvento(
          tipo: AtendimentoEvento.tipoConectado,
          tenantId: 'tenant-1',
          payload: {'intervalo_s': 25},
        ),
      );
      await Future<void>.delayed(const Duration(milliseconds: 500));

      expect(gateway.chamadasList, antes + 1);
      await controller.close();
    });

    test('erro no stream não altera o estado carregado', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway, comStream: true);
      await controller.carregar();
      final estadoAntes = controller.state;

      gateway.eventos.addError(GrpcError.unavailable('stream caiu'));
      await Future<void>.delayed(const Duration(milliseconds: 100));

      expect(controller.state, same(estadoAntes));
      await controller.close();
    });

    test('sem fonte de eventos o controller funciona igual', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway);

      await controller.carregar();

      expect(controller.state, isA<SuccessState<KanbanViewModel>>());
      await controller.close();
    });
  });

  group('colunas do quadro', () {
    test('as colunas vem do fluxo, nao dos atendimentos', () async {
      // O defeito que isto cobre: derivar as colunas dos dados fazia uma coluna
      // vazia sumir (nao havia para onde arrastar) e um quadro sem conversa
      // nenhuma abrir em branco, como se estivesse quebrado.
      final gateway = FakeAtendimentoGateway();
      final controller = _controller(gateway);

      await controller.carregar();

      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.colunas, hasLength(3));
      expect(estado.data.temQuadro, isTrue);
      await controller.close();
    });

    test('sem fluxo cadastrado, o quadro se declara vazio', () async {
      final gateway = FakeAtendimentoGateway()
        ..colunas = const []
        ..fluxos = const [];
      final u = usecasesSobre(gateway);
      final controller = KanbanController(
        listUsecase: u.list,
        moveUsecase: u.move,
        fluxosUsecase: u.fluxos,
        colunasUsecase: u.colunas,
        statusUsecase: u.status,
      );

      await controller.carregar();

      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.temQuadro, isFalse);
      await controller.close();
    });

    test('conversa fora das colunas conhecidas nao desaparece', () async {
      // Chegou antes do fluxo existir, ou aponta para coluna ja removida.
      // Esconde-la faria sumir atendimento de verdade.
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 999)],
      );
      final controller = _controller(gateway);

      await controller.carregar();

      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.semColuna.single.id, 1);
      await controller.close();
    });

    test('a lista de fluxos e buscada uma vez so', () async {
      // Configuracao muda raramente; rebusca-la a cada recarga triplicaria as
      // idas ao servidor durante uma rajada de mensagens.
      final gateway = FakeAtendimentoGateway();
      final controller = _controller(gateway);

      await controller.carregar();
      await controller.carregar();
      await controller.recarregarAposEvento();

      expect(gateway.chamadasList, 3, reason: 'a fila sim, a cada vez');
      await controller.close();
    });
  });

  group('status segue a coluna', () {
    test('mover para finalizacao ja marca o cartao como resolvido', () async {
      // Sem isto, o cartao apareceria na coluna de finalizacao ainda marcado
      // como "na fila" ate a proxima recarga.
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway);
      await controller.carregar();

      await controller.moverCard(
        atendimentoId: 1,
        etapaOrigemId: 10,
        etapaDestinoId: 30,
      );

      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.porEtapa[30]?.single.status, 'resolvido');
      await controller.close();
    });

    test('coluna desconhecida nao inventa estado', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway);
      await controller.carregar();

      await controller.moverCard(
        atendimentoId: 1,
        etapaOrigemId: 10,
        etapaDestinoId: 777,
      );

      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.porEtapa[777]?.single.status, 'fila');
      await controller.close();
    });
  });

  group('definirStatus', () {
    test('repassa o status e recarrega o quadro', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final controller = _controller(gateway);
      await controller.carregar();
      final antes = gateway.chamadasList;

      final erro = await controller.definirStatus(
        atendimentoId: 1,
        status: 'resolvido',
      );

      expect(erro, isNull);
      expect(gateway.statusRecebido, 'resolvido');
      expect(gateway.chamadasList, greaterThan(antes));
      await controller.close();
    });

    test('recusa do servidor volta como erro, sem recarregar', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      )..erroStatus = GrpcError.permissionDenied('flow_permissions');
      final controller = _controller(gateway);
      await controller.carregar();
      final antes = gateway.chamadasList;

      final erro = await controller.definirStatus(
        atendimentoId: 1,
        status: 'resolvido',
      );

      expect(erro, isA<SetStatusAcessoNegado>());
      expect(gateway.chamadasList, antes);
      await controller.close();
    });
  });
  group('desfecho da finalizacao', () {
    test('o nome da coluna decide entre resolver e cancelar', () {
      // Um fluxo nasce com "Resolvido" e "Cancelado", ambas de finalizacao.
      // Trata-las igual faria o cartao aparecer como resolvido no instante em
      // que alguem o cancelou.
      const resolvido = ColunaDoQuadro(
        id: 1,
        nome: 'Resolvido',
        cor: '#66CDAA',
        ordem: 4,
        tipo: 'finalizacao',
      );
      const cancelado = ColunaDoQuadro(
        id: 2,
        nome: 'Cancelado',
        cor: '#FA8072',
        ordem: 5,
        tipo: 'finalizacao',
      );

      expect(resolvido.statusResultante, 'resolvido');
      expect(cancelado.statusResultante, 'cancelado');
    });

    test('aceita as variacoes que o tenant escreve', () {
      for (final nome in ['Cancelamento', 'cancelados', 'CANCELADO']) {
        final coluna = ColunaDoQuadro(
          id: 1,
          nome: nome,
          cor: '#000000',
          ordem: 1,
          tipo: 'finalizacao',
        );
        expect(coluna.statusResultante, 'cancelado', reason: nome);
      }
    });

    test('arquivar tambem tem desfecho proprio', () {
      const coluna = ColunaDoQuadro(
        id: 1,
        nome: 'Arquivado',
        cor: '#000000',
        ordem: 1,
        tipo: 'finalizacao',
      );
      expect(coluna.statusResultante, 'arquivado');
    });

    testWidgets('arrastar para "Cancelado" marca o cartao como cancelado', (
      tester,
    ) async {
      final gateway =
          FakeAtendimentoGateway(
              fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
            )
            ..colunas = const [
              ColunaDoQuadro(
                id: 10,
                nome: 'Fila de Atendimento',
                cor: '#B0C4DE',
                ordem: 1,
                tipo: 'fila',
              ),
              ColunaDoQuadro(
                id: 40,
                nome: 'Cancelado',
                cor: '#FA8072',
                ordem: 5,
                tipo: 'finalizacao',
              ),
            ];
      final controller = _controller(gateway);
      await controller.carregar();

      await controller.moverCard(
        atendimentoId: 1,
        etapaOrigemId: 10,
        etapaDestinoId: 40,
      );

      final estado = controller.state as SuccessState<KanbanViewModel>;
      expect(estado.data.porEtapa[40]?.single.status, 'cancelado');
      await controller.close();
    });
  });

  // ─── P1: busca e filtros ───────────────────────────────────────────────────
  group('busca e filtros (P1)', () {
    test('a busca vai para o gateway depois da pausa de digitação', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final c = _controller(gateway);
      await c.carregar();
      final antes = gateway.chamadasList;

      c.digitarBusca('5531');
      c.digitarBusca('55319');
      // Enquanto o dedo está no teclado, ninguém consulta o servidor.
      expect(gateway.chamadasList, antes);

      await Future<void>.delayed(const Duration(milliseconds: 500));
      expect(gateway.chamadasList, antes + 1);
      expect(gateway.ultimaBusca, '55319');
      await c.close();
    });

    test('"minhas" e "não lidas" combinam e recarregam na hora', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final c = _controller(gateway);
      await c.carregar();

      await c.alternarFiltro(meus: true);
      await c.alternarFiltro(naoLidas: true);

      expect(gateway.ultimoSomenteMeus, isTrue);
      expect(gateway.ultimoSomenteNaoLidos, isTrue);
      expect(c.temFiltro, isTrue);
      await c.close();
    });

    test('limpar devolve o quadro inteiro', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 1, etapaAtualId: 10)],
      );
      final c = _controller(gateway);
      await c.carregar();
      await c.alternarFiltro(meus: true, naoLidas: true);

      await c.limparFiltros();

      expect(c.temFiltro, isFalse);
      expect(gateway.ultimaBusca, '');
      expect(gateway.ultimoSomenteMeus, isFalse);
      expect(gateway.ultimoSomenteNaoLidos, isFalse);
      await c.close();
    });
  });
  // ─── P4: operação do quadro ───────────────────────────────────────────────
  group('operação do quadro (P4)', () {
    test('atribuir a mim recarrega o quadro', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 7, etapaAtualId: 10)],
      );
      final c = _controller(gateway);
      await c.carregar();
      final recargas = gateway.chamadasList;

      final erro = await c.atribuir(atendimentoId: 7);

      expect(erro, isNull);
      expect(gateway.operacoesDoQuadro, ['atribuir:7:0']);
      expect(gateway.chamadasList, recargas + 1);
      await c.close();
    });

    test('conversa que já tem dono devolve recusa explicada', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 7, etapaAtualId: 10)],
      )..atribuicaoAceita = false;
      final c = _controller(gateway);
      await c.carregar();

      final erro = await c.atribuir(atendimentoId: 7);

      // Sem isso a tela ficaria muda e pareceria que o clique não pegou.
      expect(erro, isA<QuadroOperacaoRecusada>());
      expect(erro!.message, contains('outro atendente'));
      await c.close();
    });

    test('prioridade e transferência chegam ao servidor', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 7, etapaAtualId: 10)],
      );
      final c = _controller(gateway);
      await c.carregar();

      await c.definirPrioridade(atendimentoId: 7, prioridade: 'urgente');
      final (destino, erro) = await c.transferirParaFluxo(
        atendimentoId: 7,
        fluxoId: 2,
      );

      expect(gateway.operacoesDoQuadro, ['prioridade:7:urgente', 'fluxo:7:2']);
      expect(destino, 'Suporte');
      expect(erro, isNull);
      await c.close();
    });

    test('exportar leva o mesmo recorte que está na tela', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [atendimentoDeTeste(id: 7, etapaAtualId: 10)],
      )..csvDoQuadro = [1, 2, 3];
      final c = _controller(gateway);
      await c.carregar();
      await c.alternarFiltro(meus: true);
      c.digitarBusca('maria');
      await Future<void>.delayed(const Duration(milliseconds: 500));

      final (csv, erro) = await c.exportar();

      expect(erro, isNull);
      expect(csv, [1, 2, 3]);
      expect(gateway.operacoesDoQuadro.last, 'exportar:maria:true:false');
      await c.close();
    });
  });
  group('revisão das respostas da IA (P16)', () {
    test('o filtro "a revisar" deixa só os cartões marcados', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [
          atendimentoDeTeste(id: 1, etapaAtualId: 10, revisaoPendente: true),
          atendimentoDeTeste(id: 2, etapaAtualId: 10),
        ],
      );
      final c = _controller(gateway);
      await c.carregar();

      await c.alternarFiltro(revisar: true);

      final vm = (c.state as SuccessState<KanbanViewModel>).data;
      final ids = vm.porEtapa.values.expand((l) => l).map((a) => a.id);
      expect(ids, [1]);
      expect(c.temFiltro, isTrue);

      await c.limparFiltros();
      expect(c.somenteRevisar, isFalse);
      await c.close();
    });

    test('marcar como revisado chega ao gateway e recarrega', () async {
      final gateway = FakeAtendimentoGateway(
        fila: [
          atendimentoDeTeste(id: 7, etapaAtualId: 10, revisaoPendente: true),
        ],
      );
      final c = _controller(gateway);
      await c.carregar();

      final erro = await c.marcarRevisado(7);

      expect(erro, isNull);
      expect(gateway.revisados, [7]);
      await c.close();
    });
  });

  // ─── P6: foto do contato no R2 ─────────────────────────────────────────────
  group('foto do contato (P6)', () {
    AtendimentoResumo comFoto(String url) => AtendimentoResumo(
      id: 1,
      contatoId: 4,
      status: 'fila',
      etapaAtualId: 10,
      assunto: 'Assunto 1',
      prioridade: 'normal',
      dataInicio: DateTime(2026, 1, 1),
      contatoFotoUrl: url,
    );

    String fotoNaTela(KanbanController c) {
      final vm = (c.state as SuccessState<KanbanViewModel>).data;
      return vm.porEtapa[10]!.single.contatoFotoUrl;
    }

    const assinadaA =
        'https://r2.exemplo/contatos/4/avatar-aaaa1111.jpg?X-Amz-Signature=1';
    const assinadaB =
        'https://r2.exemplo/contatos/4/avatar-aaaa1111.jpg?X-Amz-Signature=2';
    const outraFoto =
        'https://r2.exemplo/contatos/4/avatar-bbbb2222.jpg?X-Amz-Signature=3';

    test(
      'contato.foto_atualizada recarrega o quadro pelo debounce e traz a foto nova',
      () async {
        final gateway = FakeAtendimentoGateway(fila: [comFoto(assinadaA)]);
        final c = _controller(gateway, comStream: true);
        await c.carregar();
        final antes = gateway.chamadasList;

        gateway.fila = [comFoto(outraFoto)];
        gateway.eventos.add(
          const AtendimentoEvento(
            tipo: 'contato.foto_atualizada',
            tenantId: 'tenant-1',
            payload: {'contato_id': 4},
          ),
        );
        // Antes do debounce, nada de ida ao servidor.
        await Future<void>.delayed(const Duration(milliseconds: 100));
        expect(gateway.chamadasList, antes);

        await Future<void>.delayed(const Duration(milliseconds: 500));
        expect(gateway.chamadasList, antes + 1);
        // Outro objeto no storage: a regra do C17 não segura a URL antiga.
        expect(fotoNaTela(c), outraFoto);
        await c.close();
      },
    );

    test(
      'recarga com nova assinatura do mesmo objeto mantém a URL da tela',
      () async {
        var agora = DateTime(2026, 10, 2, 12);
        final gateway = FakeAtendimentoGateway(fila: [comFoto(assinadaA)]);
        final c = _controller(gateway, agora: () => agora);
        await c.carregar();
        expect(fotoNaTela(c), assinadaA);

        gateway.fila = [comFoto(assinadaB)];
        agora = agora.add(const Duration(minutes: 30));
        await c.carregar();

        expect(fotoNaTela(c), assinadaA, reason: 'fresca: < 80% de 3600 s');
        await c.close();
      },
    );

    test('URL perto de vencer é trocada pela nova assinatura', () async {
      var agora = DateTime(2026, 10, 2, 12);
      final gateway = FakeAtendimentoGateway(fila: [comFoto(assinadaA)]);
      final c = _controller(gateway, agora: () => agora);
      await c.carregar();

      gateway.fila = [comFoto(assinadaB)];
      agora = agora.add(
        KanbanController.frescorDaFoto + const Duration(seconds: 1),
      );
      await c.carregar();
      expect(fotoNaTela(c), assinadaB);

      // A nova passa a ser a referência: a próxima recarga a mantém.
      gateway.fila = [comFoto(assinadaA)];
      agora = agora.add(const Duration(minutes: 1));
      await c.carregar();
      expect(fotoNaTela(c), assinadaB);
      await c.close();
    });

    test('contato sem foto volta às iniciais (URL vazia)', () async {
      final gateway = FakeAtendimentoGateway(fila: [comFoto(assinadaA)]);
      final c = _controller(gateway);
      await c.carregar();

      gateway.fila = [comFoto('')];
      await c.carregar();

      expect(fotoNaTela(c), isEmpty);
      await c.close();
    });
  });

  test('o quadro mostra só as conversas do fluxo aberto', () async {
    // A lista vem do tenant inteiro: sem o recorte, a conversa de outro fluxo
    // aparecia numa coluna "Sem coluna" que o quadro não tem.
    AtendimentoResumo de(int id, int? fluxo) => AtendimentoResumo(
      id: id,
      contatoId: id,
      status: 'fila',
      fluxoAtendimentoId: fluxo,
      etapaAtualId: 10,
      assunto: 'Assunto $id',
      prioridade: 'normal',
      dataInicio: DateTime(2026, 1, 1),
    );
    final gateway = FakeAtendimentoGateway(
      fila: [de(1, 1), de(2, 2), de(3, null)],
    );
    final c = _controller(gateway);

    await c.carregar();

    final estado = c.state as SuccessState<KanbanViewModel>;
    final ids = [
      for (final itens in estado.data.porEtapa.values)
        for (final a in itens) a.id,
    ]..sort();
    expect(ids, [1, 3]);
    await c.close();
  });
}
