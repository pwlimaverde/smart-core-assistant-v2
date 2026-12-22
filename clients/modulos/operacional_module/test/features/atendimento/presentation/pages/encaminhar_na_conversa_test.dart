import 'package:flutter/material.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_evento.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/encaminhamento.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/mensagem_thread.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/midia_mensagem.dart';
import 'package:operacional_module/src/features/atendimento/domain/streams/atendimento_evento_stream.dart';
import 'package:operacional_module/src/features/atendimento/domain/usecases/atendimento_usecases.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/encaminhamento_controller.dart';
import 'package:operacional_module/src/features/atendimento/presentation/controllers/vigia_de_encaminhamento.dart';
import 'package:operacional_module/src/features/atendimento/presentation/escrita_no_quadro.dart';
import 'package:operacional_module/src/features/atendimento/presentation/pages/chat_page.dart';

import '../../support/fake_gateway.dart';

/// Documento, e não imagem: a prévia não vai à rede.
MensagemThread _documento({
  String remetente = 'cliente',
  String conteudo = 'tabela.pdf',
  bool encaminhada = false,
  DateTime? quando,
}) => MensagemThread(
  id: 9,
  atendimentoId: 7,
  tipo: 'documentMessage',
  conteudo: conteudo,
  remetente: remetente,
  timestamp: quando ?? DateTime(2026, 8, 1),
  statusEnvio: 'sent',
  encaminhada: encaminhada,
  midia: const MidiaMensagem(
    tipo: TipoMidia.documento,
    urlAssinada: 'https://x/tabela.pdf',
    mimetype: 'application/pdf',
    nomeArquivo: 'tabela.pdf',
    tamanhoBytes: 2048,
  ),
);

MensagemThread _texto(
  int id,
  String conteudo, {
  required int minuto,
  String tipo = 'texto',
}) => MensagemThread(
  id: id,
  atendimentoId: 7,
  tipo: tipo,
  conteudo: conteudo,
  remetente: 'atendente',
  timestamp: DateTime(2026, 8, 1, 10, minuto),
  statusEnvio: 'sent',
);

List<DestinoDeEncaminhamento> _destinos(int quantos) => [
  for (var id = 1; id <= quantos; id++)
    DestinoDeEncaminhamento(
      atendimentoId: id,
      nome: 'Contato $id',
      telefone: '55119000000$id',
      status: 'em_atendimento',
    ),
];

void main() {
  final getIt = GetIt.instance;
  late FakeAtendimentoGateway gateway;
  int? conversaAberta;

  setUp(() {
    conversaAberta = null;
    gateway = FakeAtendimentoGateway(thread: [_documento()])
      ..destinos = (_) async => _destinos(6);
  });
  tearDown(() => getIt.reset());

  Future<void> montar(WidgetTester tester, {bool podeEscrever = true}) async {
    tester.view.physicalSize = const Size(1400, 1400);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    final u = usecasesSobre(gateway);
    getIt
      ..registerSingleton<EscritaNoQuadro>(EscritaNoQuadro(() => podeEscrever))
      ..registerSingleton<GetThreadUsecase>(u.thread)
      ..registerSingleton<SendOutboundMessageUsecase>(u.send)
      ..registerSingleton<AtendimentoEventoStream>(u.eventos)
      ..registerSingleton<GetFichaUsecase>(u.ficha)
      ..registerSingleton<CriarEtiquetaUsecase>(u.criarEtiqueta)
      ..registerSingleton<AlternarEtiquetaUsecase>(u.alternarEtiqueta)
      ..registerSingleton<CriarNotaUsecase>(u.criarNota)
      ..registerSingleton<DefinirBotDaConversaUsecase>(u.definirBot)
      ..registerSingleton<DefinirValorCampoUsecase>(u.definirValorCampo)
      ..registerSingleton<ListarDestinosEncaminhamentoUsecase>(u.destinos)
      ..registerSingleton<EncaminharMensagensUsecase>(u.encaminhar);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: PainelDeConversa(
            atendimentoId: 7,
            aoAbrirConversa: (id) => conversaAberta = id,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }

  Future<void> abrirDialogo(WidgetTester tester) async {
    await tester.tap(find.byTooltip('Encaminhar'));
    await tester.pumpAndSettle();
    expect(find.text('Encaminhar mídia'), findsOneWidget);
  }

  Future<void> marcar(WidgetTester tester, int id) async {
    final linha = find.byKey(ValueKey('destino-$id'));
    await tester.ensureVisible(linha);
    await tester.tap(linha);
    await tester.pump();
  }

  /// Solta a conversa e deixa vencer o acompanhamento da entrega.
  Future<void> desmontar(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump(VigiaDeEncaminhamento.duracao * 2);
  }

  testWidgets('escolhe dois destinos, confirma e avisa', (tester) async {
    await montar(tester);
    await abrirDialogo(tester);

    expect(find.textContaining('enviado por um cliente'), findsOneWidget);
    expect(find.text('2,0 KB'), findsWidgets);
    await marcar(tester, 1);
    await marcar(tester, 2);
    expect(find.text('2 de 5'), findsOneWidget);
    await tester.tap(find.text('Encaminhar para 2 atendimentos'));
    await tester.pumpAndSettle();

    expect(find.text('Encaminhar mídia'), findsNothing);
    expect(find.text('Encaminhando para 2 atendimentos'), findsOneWidget);
    expect(gateway.encaminhamentos.single.atendimentoIds, [1, 2]);
    expect(gateway.encaminhamentos.single.mensagemIds, [9]);
    expect(gateway.encaminhamentos.single.legenda, isEmpty);
    expect(gateway.encaminhamentos.single.actionId, isNotEmpty);
    await desmontar(tester);
  });

  testWidgets('a escolha se mantém ao mudar a busca', (tester) async {
    await montar(tester);
    await abrirDialogo(tester);
    await marcar(tester, 1);

    gateway.destinos = (_) async => const [];
    await tester.enterText(
      find.widgetWithText(TextField, 'Buscar por nome ou número'),
      'ninguém',
    );
    await tester.pump(EncaminhamentoController.esperaDaBusca);
    await tester.pumpAndSettle();

    expect(gateway.buscasDeDestinos.last, 'ninguém');
    expect(
      find.text('Nenhum atendimento em aberto encontrado.'),
      findsOneWidget,
    );
    expect(find.byKey(const ValueKey('marcado-1')), findsOneWidget);
    expect(find.text('Encaminhar para 1 atendimento'), findsOneWidget);
    await desmontar(tester);
  });

  testWidgets('no quinto destino os demais ficam travados', (tester) async {
    await montar(tester);
    await abrirDialogo(tester);
    for (var id = 1; id <= 5; id++) {
      await marcar(tester, id);
    }
    final sexto = tester.widget<CheckboxListTile>(
      find.byKey(const ValueKey('destino-6')),
    );
    expect(sexto.onChanged, isNull);
    expect(find.text('5 de 5'), findsOneWidget);
    await desmontar(tester);
  });

  testWidgets('parcial mostra só os recusados e o motivo', (tester) async {
    gateway.aoEncaminhar = (p) async => [
      for (final id in p.atendimentoIds)
        ResultadoDoEncaminhamento(
          atendimentoId: id,
          aceito: id == 1,
          mensagemIds: [if (id == 1) 71],
          motivo: id == 1 ? '' : 'O atendimento já foi encerrado',
        ),
    ];
    await montar(tester);
    await abrirDialogo(tester);
    await marcar(tester, 1);
    await marcar(tester, 2);
    await tester.tap(find.text('Encaminhar para 2 atendimentos'));
    await tester.pumpAndSettle();

    expect(find.text('Encaminhar mídia'), findsOneWidget);
    expect(find.byKey(const ValueKey('recusado-2')), findsOneWidget);
    expect(find.byKey(const ValueKey('recusado-1')), findsNothing);
    expect(find.text('O atendimento já foi encerrado'), findsOneWidget);
    expect(find.text('Tentar de novo'), findsOneWidget);
    await desmontar(tester);
  });

  testWidgets('entrega que falha depois avisa e leva à conversa', (
    tester,
  ) async {
    await montar(tester);
    await abrirDialogo(tester);
    await marcar(tester, 3);
    await tester.tap(find.text('Encaminhar para 1 atendimento'));
    await tester.pumpAndSettle();
    ScaffoldMessenger.of(
      tester.element(find.byType(PainelDeConversa)),
    ).clearSnackBars();
    await tester.pumpAndSettle();

    gateway.eventos.add(
      const AtendimentoEvento(
        tipo: 'mensagem.status_atualizado',
        tenantId: 't',
        payload: {'atendimento_id': 3, 'mensagem_id': 103, 'status': 'failed'},
      ),
    );
    await tester.pumpAndSettle();
    expect(
      find.text('Não foi possível entregar a mídia a um atendimento.'),
      findsOneWidget,
    );
    await tester.tap(find.text('Abrir conversa'));
    await tester.pumpAndSettle();
    expect(conversaAberta, 3);
    await desmontar(tester);
  });

  testWidgets('legenda do atendente vem preenchida, sem aviso de cliente', (
    tester,
  ) async {
    gateway.thread = [
      _documento(remetente: 'atendente', conteudo: 'Tabela nova'),
    ];
    await montar(tester);
    await abrirDialogo(tester);
    expect(find.widgetWithText(TextField, 'Tabela nova'), findsOneWidget);
    expect(find.textContaining('enviado por um cliente'), findsNothing);
    await desmontar(tester);
  });

  group('seleção de várias mensagens', () {
    setUp(() {
      gateway.thread = [
        _texto(8, 'Segue a tabela', minuto: 1),
        _documento(quando: DateTime(2026, 8, 1, 10, 2)),
        _texto(10, 'Qualquer dúvida, chame', minuto: 3),
        // Figurinha: aparece, mas não pode ser marcada.
        _texto(11, 'figurinha', minuto: 4, tipo: 'stickerMessage'),
      ];
    });

    Future<void> selecionar(WidgetTester tester, String texto) async {
      await tester.tap(find.text(texto), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Selecionar'));
      await tester.pumpAndSettle();
    }

    Future<void> escolher(WidgetTester tester, int id) async {
      await tester.tap(find.byKey(ValueKey('escolher-$id')));
      await tester.pumpAndSettle();
    }

    testWidgets('texto e mídia saem juntos, na ordem da conversa', (
      tester,
    ) async {
      await montar(tester);
      await selecionar(tester, 'Qualquer dúvida, chame');
      expect(find.text('1 selecionada'), findsOneWidget);
      // Clicar na própria bolha também marca.
      await tester.tap(find.text('Segue a tabela'), warnIfMissed: false);
      await tester.pumpAndSettle();
      await escolher(tester, 9);
      expect(find.text('3 selecionadas'), findsOneWidget);
      final figurinha = tester.widget<Checkbox>(
        find.byKey(const ValueKey('escolher-11')),
      );
      expect(figurinha.onChanged, isNull);

      await tester.tap(find.text('Encaminhar'));
      await tester.pumpAndSettle();
      expect(find.text('Encaminhar 3 mensagens'), findsOneWidget);
      expect(find.text('2 textos, 1 documento'), findsOneWidget);
      expect(find.text('Legenda (opcional)'), findsNothing);
      await marcar(tester, 1);
      await marcar(tester, 2);
      await tester.tap(find.text('Encaminhar para 2 atendimentos'));
      await tester.pumpAndSettle();

      final pedido = gateway.encaminhamentos.single;
      expect(pedido.mensagemIds, [8, 9, 10]);
      expect(pedido.atendimentoIds, [1, 2]);
      expect(pedido.legenda, isNull);
      expect(
        find.text('Encaminhando 3 mensagens para 2 atendimentos'),
        findsOneWidget,
      );
      expect(find.byType(Checkbox), findsNothing);
      await desmontar(tester);
    });

    testWidgets('desistir do diálogo mantém a escolha; o X a limpa', (
      tester,
    ) async {
      await montar(tester);
      await selecionar(tester, 'Segue a tabela');
      await escolher(tester, 9);
      await tester.tap(find.text('Encaminhar'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Cancelar'));
      await tester.pumpAndSettle();
      expect(find.text('2 selecionadas'), findsOneWidget);

      await tester.tap(find.byTooltip('Cancelar seleção'));
      await tester.pumpAndSettle();
      expect(find.byType(Checkbox), findsNothing);
      expect(gateway.encaminhamentos, isEmpty);
      await desmontar(tester);
    });

    testWidgets('uma mídia só, pela seleção, ainda aceita legenda', (
      tester,
    ) async {
      await montar(tester);
      await selecionar(tester, 'Segue a tabela');
      await escolher(tester, 8);
      expect(find.text('0 selecionadas'), findsOneWidget);
      await escolher(tester, 9);
      await tester.tap(find.text('Encaminhar'));
      await tester.pumpAndSettle();
      expect(find.text('Encaminhar mídia'), findsOneWidget);
      expect(find.text('Legenda (opcional)'), findsOneWidget);
      await desmontar(tester);
    });

    testWidgets('um texto vai direto pelo menu, sem atalho na bolha', (
      tester,
    ) async {
      gateway.thread = [_texto(8, 'Segue a tabela', minuto: 1)];
      await montar(tester);
      expect(find.byTooltip('Encaminhar'), findsNothing);
      await tester.tap(find.text('Segue a tabela'), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Encaminhar'));
      await tester.pumpAndSettle();
      expect(find.text('Encaminhar mensagem'), findsOneWidget);
      await marcar(tester, 1);
      await tester.tap(find.text('Encaminhar para 1 atendimento'));
      await tester.pumpAndSettle();
      expect(gateway.encaminhamentos.single.mensagemIds, [8]);
      expect(gateway.encaminhamentos.single.legenda, isNull);
      await desmontar(tester);
    });

    testWidgets('trava na trigésima mensagem', (tester) async {
      gateway.thread = [
        for (var i = 1; i <= 31; i++) _texto(i, 'm$i', minuto: i),
      ];
      await montar(tester);
      tester.view.physicalSize = const Size(1400, 3000);
      await tester.pumpAndSettle();
      await selecionar(tester, 'm1');
      for (var i = 2; i <= 31; i++) {
        await escolher(tester, i);
      }
      expect(find.text('30 selecionadas'), findsOneWidget);
      expect(
        find.text('Selecione no máximo 30 mensagens por vez.'),
        findsOneWidget,
      );
      await desmontar(tester);
    });
  });

  testWidgets('quem só lê não vê a ação', (tester) async {
    await montar(tester, podeEscrever: false);
    expect(find.byTooltip('Encaminhar'), findsNothing);
    await desmontar(tester);
  });

  testWidgets('botão direito na mídia abre o menu; responder continua lá', (
    tester,
  ) async {
    gateway.thread = [_documento(encaminhada: true)];
    await montar(tester);
    expect(find.text('Encaminhada'), findsOneWidget);

    await tester.tap(find.text('Encaminhada'), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    expect(find.text('Responder'), findsOneWidget);
    expect(find.text('Encaminhar'), findsOneWidget);
    await tester.tap(find.text('Responder'));
    await tester.pumpAndSettle();
    expect(find.text('Responder'), findsNothing);
    expect(find.byTooltip('Cancelar resposta'), findsOneWidget);
    await desmontar(tester);
  });
}
