import 'dart:async';

import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:mocktail/mocktail.dart';
import 'package:tenant_module/src/features/contatos/domain/services/juncao_de_contatos.dart';
import 'package:tenant_module/src/features/contatos/presentation/widgets/dialogo_duplicados.dart';
import 'package:tenant_module/src/features/contatos/presentation/widgets/dialogo_juncoes.dart';
import 'package:tenant_module/src/features/contatos/presentation/widgets/dialogo_juntar.dart';

import 'support/juncao.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

/// F5 (plano 47) — juntar contatos da mesma pessoa e desfazer.
void main() {
  late _MockAdminClient client;

  setUpAll(() {
    registerFallbackValue(proto.PreverUniaoDeContatosRequest());
    registerFallbackValue(proto.JuntarContatosRequest());
    registerFallbackValue(proto.ListarUnioesDeContatosRequest());
    registerFallbackValue(proto.DesfazerUniaoDeContatosRequest());
    registerFallbackValue(proto.ListarSugestoesDeUniaoRequest());
    registerFallbackValue(proto.MarcarContatosDistintosRequest());
  });
  setUp(() => client = _MockAdminClient());

  JuncaoDeContatos juncao() => juncaoCom(client);

  Int64 ms(DateTime d) => Int64(d.millisecondsSinceEpoch);

  /// O contato 1 é o mais novo; o 2, o mais antigo.
  proto.ContatoDaUniao pessoa(int id) => proto.ContatoDaUniao(
    id: id,
    nome: id == 1 ? 'Ana Nova' : 'Ana Exemplo',
    telefone: '551199999000$id',
    criadoEm: ms(DateTime(id == 1 ? 2026 : 2024)),
    numeros: 1,
    conversas: id == 1 ? 3 : 7,
    conversasAbertas: id == 1 ? 1 : 0,
    iaAtiva: id == 1,
    comNumeroIgnorado: id == 2,
  );

  /// A prévia segue a ordem pedida, como no servidor.
  void respondePrevia() {
    when(() => client.preverUniaoDeContatos(any())).thenAnswer((inv) {
      final req =
          inv.positionalArguments.first as proto.PreverUniaoDeContatosRequest;
      return respostaGrpc(
        proto.PreverUniaoDeContatosResponse(
          principal: pessoa(req.principalId),
          unido: pessoa(req.unidoId),
          conflitos: [
            proto.ConflitoDaUniao(
              campo: 'cargo',
              doPrincipal: 'cargo de ${req.principalId}',
              doUnido: 'cargo de ${req.unidoId}',
            ),
          ],
          resumo: 'r-${req.principalId}-${req.unidoId}',
        ),
      );
    });
  }

  Future<bool? Function()> abrir(
    WidgetTester tester,
    Future<bool> Function(BuildContext) acao,
  ) async {
    tester.view.physicalSize = const Size(1000, 1400);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    bool? retorno;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Builder(
            builder: (context) => ElevatedButton(
              onPressed: () async => retorno = await acao(context),
              child: const Text('abrir'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('abrir'));
    await tester.pumpAndSettle();
    return () => retorno;
  }

  Future<bool? Function()> abrirPrevia(WidgetTester tester) =>
      abrir(tester, (c) => abrirJuncao(c, juncao(), contatoA: 1, contatoB: 2));

  Finder dentro(String chave, String texto) => find.descendant(
    of: find.byKey(ValueKey(chave)),
    matching: find.text(texto),
  );

  testWidgets('sugere ficar com o mais antigo e avisa o que muda', (
    tester,
  ) async {
    respondePrevia();
    await abrirPrevia(tester);

    expect(dentro('juncao-principal', 'Ana Exemplo'), findsOneWidget);
    expect(dentro('juncao-unido', 'Ana Nova'), findsOneWidget);
    expect(find.text('Juntar em Ana Exemplo'), findsOneWidget);
    expect(find.textContaining('3 (1 em aberto)'), findsOneWidget);
    expect(find.textContaining('fica desligada'), findsOneWidget);
    expect(find.textContaining('lista branca'), findsOneWidget);
  });

  testWidgets('junta com a escolha feita e o resumo da prévia mostrada', (
    tester,
  ) async {
    respondePrevia();
    when(() => client.juntarContatos(any())).thenAnswer(
      (_) => respostaGrpc(
        proto.JuntarContatosResponse(uniaoId: 5, conversas: 3, numeros: 1),
      ),
    );
    final juntou = await abrirPrevia(tester);

    await tester.tap(find.byKey(const ValueKey('escolha-cargo-unido')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('confirmar-juncao')));
    await tester.pumpAndSettle();

    final enviado =
        verify(() => client.juntarContatos(captureAny())).captured.single
            as proto.JuntarContatosRequest;
    expect((enviado.principalId, enviado.unidoId), (2, 1));
    expect(enviado.camposDoUnido, ['cargo']);
    expect(enviado.resumo, 'r-2-1');
    expect(juntou(), isTrue);
    expect(find.byType(DialogoJuntar), findsNothing);
  });

  testWidgets('enquanto grava, a janela não fecha', (tester) async {
    respondePrevia();
    final lenta = Completer<proto.JuntarContatosResponse>();
    when(
      () => client.juntarContatos(any()),
    ).thenAnswer((_) => FakeResponseFuture(lenta.future));
    final juntou = await abrirPrevia(tester);

    await tester.tap(find.byKey(const ValueKey('confirmar-juncao')));
    await tester.pump();
    await tester.tap(find.text('Cancelar'));
    await tester.tapAt(const Offset(5, 5));
    await tester.pumpAndSettle();
    expect(find.text('Juntar contatos'), findsOneWidget);

    lenta.complete(proto.JuntarContatosResponse(uniaoId: 5));
    await tester.pumpAndSettle();
    expect(find.text('Juntar contatos'), findsNothing);
    expect(juntou(), isTrue);
  });

  testWidgets('trocar quem fica refaz a prévia e zera as escolhas', (
    tester,
  ) async {
    respondePrevia();
    when(
      () => client.juntarContatos(any()),
    ).thenAnswer((_) => respostaGrpc(proto.JuntarContatosResponse(uniaoId: 5)));
    await abrirPrevia(tester);

    await tester.tap(find.byKey(const ValueKey('escolha-cargo-unido')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('trocar-principal')));
    await tester.pumpAndSettle();
    expect(find.text('Juntar em Ana Nova'), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('confirmar-juncao')));
    await tester.pumpAndSettle();

    final enviado =
        verify(() => client.juntarContatos(captureAny())).captured.single
            as proto.JuntarContatosRequest;
    expect((enviado.principalId, enviado.unidoId), (1, 2));
    expect(enviado.camposDoUnido, isEmpty);
  });

  testWidgets('se algo mudou, mostra a prévia nova e não junta', (
    tester,
  ) async {
    respondePrevia();
    when(() => client.juntarContatos(any())).thenAnswer(
      (_) => falhaGrpc(
        proto.GrpcError.failedPrecondition(
          'um dos contatos mudou depois da prévia. Confira de novo.',
        ),
      ),
    );
    final juntou = await abrirPrevia(tester);
    clearInteractions(client);
    await tester.tap(find.byKey(const ValueKey('confirmar-juncao')));
    await tester.pumpAndSettle();

    expect(find.textContaining('mudou depois da prévia'), findsOneWidget);
    expect(find.byKey(const ValueKey('confirmar-juncao')), findsOneWidget);
    verify(() => client.preverUniaoDeContatos(any())).called(1);
    expect(juntou(), isNull);
  });

  group('Junções', () {
    void respondeLista() =>
        when(() => client.listarUnioesDeContatos(any())).thenAnswer(
          (_) => respostaGrpc(
            proto.ListarUnioesDeContatosResponse(
              itens: [
                proto.UniaoDeContatos(
                  id: 5,
                  principalNome: 'Ana Exemplo',
                  unidoNome: 'Ana Nova',
                  criadoEm: ms(DateTime(2026, 12, 1)),
                  expiraEm: ms(DateTime(2026, 12, 31)),
                  podeDesfazer: true,
                ),
                proto.UniaoDeContatos(
                  id: 4,
                  principalNome: 'Beto',
                  unidoNome: 'Beto Loja',
                  desfeita: true,
                ),
              ],
            ),
          ),
        );

    testWidgets('mostra o prazo e só desfaz o que pode', (tester) async {
      respondeLista();
      await abrir(tester, (c) => abrirJuncoes(c, juncao()));

      expect(find.textContaining('até 31/12/2026'), findsOneWidget);
      TextButton botao(int id) =>
          tester.widget(find.byKey(ValueKey('desfazer-juncao-$id')));
      expect(botao(5).onPressed, isNotNull);
      expect(botao(4).onPressed, isNull);
    });

    testWidgets('desfaz e diz quais campos ficaram', (tester) async {
      respondeLista();
      when(() => client.desfazerUniaoDeContatos(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.DesfazerUniaoDeContatosResponse(camposMantidos: ['cargo']),
        ),
      );
      final mudou = await abrir(tester, (c) => abrirJuncoes(c, juncao()));

      await tester.tap(find.byKey(const ValueKey('desfazer-juncao-5')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirmar-desfazer-juncao')));
      await tester.pumpAndSettle();
      expect(find.textContaining('ficaram como estão'), findsOneWidget);
      expect(find.textContaining('Cargo'), findsOneWidget);

      await tester.tap(find.text('Fechar'));
      await tester.pumpAndSettle();
      expect(mudou(), isTrue);
    });

    testWidgets('a recusa do servidor aparece na janela', (tester) async {
      respondeLista();
      when(() => client.desfazerUniaoDeContatos(any())).thenAnswer(
        (_) => falhaGrpc(
          proto.GrpcError.failedPrecondition('há uma junção mais nova'),
        ),
      );
      final mudou = await abrir(tester, (c) => abrirJuncoes(c, juncao()));
      await tester.tap(find.byKey(const ValueKey('desfazer-juncao-5')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirmar-desfazer-juncao')));
      await tester.pumpAndSettle();

      expect(find.text('há uma junção mais nova'), findsOneWidget);
      await tester.tap(find.text('Fechar'));
      await tester.pumpAndSettle();
      expect(mudou(), isFalse);
    });
  });

  group('Possíveis duplicados', () {
    void respondeSugestoes() =>
        when(() => client.listarSugestoesDeUniao(any())).thenAnswer(
          (_) => respostaGrpc(
            proto.ListarSugestoesDeUniaoResponse(
              itens: [
                proto.SugestaoDeUniao(
                  a: pessoa(1),
                  b: pessoa(2),
                  motivos: ['mesmo_nome', 'mesma_importacao'],
                  forte: true,
                ),
              ],
            ),
          ),
        );

    testWidgets('diz o motivo, e o par recusado sai da lista', (tester) async {
      respondeSugestoes();
      when(
        () => client.marcarContatosDistintos(any()),
      ).thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
      final juntou = await abrir(tester, (c) => abrirDuplicados(c, juncao()));
      expect(
        find.text(
          'Muito provável: mesmo nome, vieram juntos no mesmo cartão '
          'importado.',
        ),
        findsOneWidget,
      );

      await tester.tap(find.byKey(const ValueKey('distintos-1-2')));
      await tester.pumpAndSettle();
      final enviado =
          verify(() => client.marcarContatosDistintos(captureAny()))
                  .captured
                  .single
              as proto.MarcarContatosDistintosRequest;
      expect((enviado.contatoAId, enviado.contatoBId), (1, 2));
      expect(find.byKey(const ValueKey('duplicado-1-2')), findsNothing);
      await tester.tap(find.text('Fechar'));
      await tester.pumpAndSettle();
      expect(juntou(), isFalse);
    });

    testWidgets('juntar passa pela prévia e recarrega os pares', (
      tester,
    ) async {
      respondeSugestoes();
      respondePrevia();
      when(() => client.juntarContatos(any())).thenAnswer(
        (_) => respostaGrpc(proto.JuntarContatosResponse(uniaoId: 5)),
      );
      final juntou = await abrir(tester, (c) => abrirDuplicados(c, juncao()));
      await tester.tap(find.byKey(const ValueKey('juntar-par-1-2')));
      await tester.pumpAndSettle();
      verifyNever(() => client.juntarContatos(any()));
      await tester.tap(find.byKey(const ValueKey('confirmar-juncao')));
      await tester.pumpAndSettle();

      verify(() => client.listarSugestoesDeUniao(any())).called(2);
      await tester.tap(find.text('Fechar'));
      await tester.pumpAndSettle();
      expect(juntou(), isTrue);
    });
  });
}
