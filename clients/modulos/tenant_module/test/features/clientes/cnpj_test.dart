import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:mocktail/mocktail.dart';
import 'package:return_success_or_error/return_success_or_error.dart';
import 'package:tenant_module/src/features/clientes/data/datasources/clientes_datasources.dart';
import 'package:tenant_module/src/features/clientes/data/repositories/clientes_repositories.dart';
import 'package:tenant_module/src/features/clientes/domain/errors/clientes_errors.dart';
import 'package:tenant_module/src/features/clientes/domain/model/cartao_cnpj.dart';
import 'package:tenant_module/src/features/clientes/domain/model/cliente.dart';
import 'package:tenant_module/src/features/clientes/domain/parameters/clientes_parameters.dart';
import 'package:tenant_module/src/features/clientes/domain/usecases/clientes_usecases.dart';
import 'package:tenant_module/src/features/clientes/presentation/controllers/clientes_controllers.dart';
import 'package:tenant_module/src/features/clientes/presentation/widgets/dialogo_cliente.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

/// C3 (plano 44) — cadastro de cliente com "Buscar" pelo CNPJ.
void main() {
  late _MockAdminClient client;

  setUpAll(() {
    registerFallbackValue(proto.ListMyClientesRequest());
    registerFallbackValue(proto.CreateMyClienteRequest());
    registerFallbackValue(proto.UpdateMyClienteRequest());
    registerFallbackValue(proto.ConsultarCnpjRequest());
  });
  setUp(() {
    client = _MockAdminClient();
    when(
      () => client.listMyClientes(any()),
    ).thenAnswer((_) => respostaGrpc(proto.ListMyClientesResponse()));
    when(() => client.createMyCliente(any())).thenAnswer(
      (_) => respostaGrpc(
        proto.MyClienteResponse(cliente: proto.MyCliente(id: 9)),
      ),
    );
  });

  ClientesController controller({bool comBusca = true}) => ClientesController(
    listar: ListarClientesUsecase(
      repository: ListarClientesRepository(
        datasource: ListarClientesDatasource(client: client),
      ),
    ),
    salvar: SalvarClienteUsecase(
      repository: SalvarClienteRepository(
        datasource: SalvarClienteDatasource(client: client),
      ),
    ),
    definirAtivo: DefinirClienteAtivoUsecase(
      repository: DefinirClienteAtivoRepository(
        datasource: DefinirClienteAtivoDatasource(client: client),
      ),
    ),
    contatos: ListarContatosDoClienteUsecase(
      repository: ListarContatosDoClienteRepository(
        datasource: ListarContatosDoClienteDatasource(client: client),
      ),
    ),
    vincular: VincularContatoUsecase(
      repository: VincularContatoRepository(
        datasource: VincularContatoDatasource(client: client),
      ),
    ),
    consultarCnpj: comBusca
        ? ConsultarCnpjUsecase(
            repository: ConsultarCnpjRepository(
              datasource: ConsultarCnpjDatasource(client: client),
            ),
          )
        : null,
  );

  proto.ConsultarCnpjResponse resposta({String situacao = 'ATIVA'}) =>
      proto.ConsultarCnpjResponse(
        encontrado: true,
        fonte: 'BrasilAPI',
        consultadoEm: Int64(DateTime(2026, 12, 16, 10).millisecondsSinceEpoch),
        observacoesSugeridas:
            'Dados públicos da Receita Federal (via BrasilAPI), consultados '
            'em 16/12/2026; podem estar desatualizados.',
        ramoSugerido: '6422-1/00 — Bancos múltiplos',
        aviso: situacao == 'ATIVA'
            ? ''
            : 'Situação cadastral na Receita: $situacao. Confira antes de '
                  'cadastrar.',
        cartao: proto.CartaoCnpj(
          razaoSocial: 'EMPRESA PUBLICA SA',
          nomeFantasia: 'EMPRESA',
          situacaoCadastral: situacao,
          cnaePrincipal: '6422100',
          cnaePrincipalDescricao: 'Bancos múltiplos',
          porte: 'DEMAIS',
          cep: '70040912',
          cidade: 'BRASILIA',
          uf: 'DF',
          telefone: '6134939002',
          capitalSocial: '1000.00',
        ),
      );

  Future<ClientesController> montar(
    WidgetTester tester, {
    bool comBusca = true,
  }) async {
    tester.view.physicalSize = const Size(1400, 2400);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    final c = controller(comBusca: comBusca);
    // O formulário abre como na tela: um diálogo sobre a página.
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (ctx) => Scaffold(
            body: Center(
              child: TextButton(
                onPressed: () => abrirCadastroDeCliente(ctx, c),
                child: const Text('abrir'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('abrir'));
    await tester.pumpAndSettle();
    expect(find.byType(FormularioDeCliente), findsOneWidget);
    return c;
  }

  Finder campo(String rotulo) => find.widgetWithText(TextField, rotulo);

  FilledButton botaoBuscar(WidgetTester tester) =>
      tester.widget<FilledButton>(find.byKey(const ValueKey('buscar-cnpj')));

  group('regras puras', () {
    test('preenche os vazios e só pergunta o que diverge', () {
      final plano = planejarPreenchimento(const [
        SugestaoDeCampo(campo: 'a', rotulo: 'A', atual: '', sugerido: 'x'),
        SugestaoDeCampo(campo: 'b', rotulo: 'B', atual: 'y', sugerido: 'z'),
        // Mesma coisa com máscara e caixa diferentes: não é divergência.
        SugestaoDeCampo(
          campo: 'c',
          rotulo: 'C',
          atual: '70.040-912',
          sugerido: '70040912',
        ),
        // A fonte não informou: nada se apaga.
        SugestaoDeCampo(campo: 'd', rotulo: 'D', atual: 'w', sugerido: ''),
      ]);
      expect(plano.preencher.map((s) => s.campo), ['a']);
      expect(plano.divergentes.map((s) => s.campo), ['b']);
    });

    test('bloco de observações entra depois do que já havia', () {
      expect(juntarObservacoes('', 'bloco'), 'bloco');
      expect(juntarObservacoes('nota', 'bloco'), 'nota\n\nbloco');
      expect(juntarObservacoes('nota', '  '), 'nota');
    });

    test('formatações do cartão', () {
      expect(formatarCnae('6422100'), '6422-1/00');
      expect(formatarDataIso('1966-08-01'), '01/08/1966');
      expect(formatarReais('120000000000.00'), r'R$ 120.000.000.000,00');
      expect(formatarReais('999.5'), r'R$ 999,50');
      expect(formatarReais('abc'), 'abc');
    });
  });

  group('dados', () {
    test('a consulta chega ao domínio com cartão, fonte e data', () async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta()));

      final res = await controller().consultarCnpj('00000000000191');

      final c = (res as Success<ConsultaCnpj, ClientesError>).value;
      expect(c.encontrado, isTrue);
      expect(c.cartao!.razaoSocial, 'EMPRESA PUBLICA SA');
      expect(c.fonte, 'BrasilAPI');
      expect(c.consultadoEm, DateTime(2026, 12, 16, 10));
      final pedido =
          verify(() => client.consultarCnpj(captureAny())).captured.single
              as proto.ConsultarCnpjRequest;
      expect(pedido.cnpj, '00000000000191');
      expect(pedido.atualizar, isFalse);
    });

    test('fonte fora do ar vira "preencha manualmente"', () async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => falhaGrpc(proto.GrpcError.unavailable('fora')));
      final res = await controller().consultarCnpj('00000000000191');
      final erro = (res as Failure).error;
      expect(erro, isA<ConsultaCnpjIndisponivel>());
      expect(erro.message, contains('preencha manualmente'));
    });

    test('limite do tenant tem mensagem própria', () async {
      when(() => client.consultarCnpj(any())).thenAnswer(
        (_) => falhaGrpc(proto.GrpcError.resourceExhausted('limite')),
      );
      final res = await controller().consultarCnpj('00000000000191');
      expect((res as Failure).error, isA<ConsultaCnpjLimite>());
    });

    test('salvar leva o e-mail e o pedido de anexar o cartão', () async {
      await SalvarClienteUsecase(
        repository: SalvarClienteRepository(
          datasource: SalvarClienteDatasource(client: client),
        ),
      )(
        const SalvarClienteParameters(
          dados: DadosCliente(nomeFantasia: 'A', email: ' a@b.com '),
          anexarCartaoCnpj: true,
        ),
      );
      final pedido =
          verify(() => client.createMyCliente(captureAny())).captured.single
              as proto.CreateMyClienteRequest;
      expect(pedido.anexarCartaoCnpj, isTrue);
      expect(pedido.dados.email, 'a@b.com');
      expect(pedido.dados.hasCartao(), isFalse, reason: 'o app não envia');
    });
  });

  group('tela', () {
    testWidgets('"Buscar" só habilita com o dígito verificador certo', (
      tester,
    ) async {
      await montar(tester);
      expect(botaoBuscar(tester).onPressed, isNull);

      await tester.enterText(campo('CNPJ (opcional)'), '00.000.000/0001-92');
      await tester.pump();
      expect(botaoBuscar(tester).onPressed, isNull, reason: 'DV errado');

      await tester.enterText(campo('CNPJ (opcional)'), '00.000.000/0001-91');
      await tester.pump();
      expect(botaoBuscar(tester).onPressed, isNotNull);

      // CNPJ alfanumérico oficial.
      await tester.enterText(campo('CNPJ (opcional)'), '00.000.000/E08G-12');
      await tester.pump();
      expect(botaoBuscar(tester).onPressed, isNotNull);
    });

    testWidgets('sem a busca registrada, o botão nem aparece', (tester) async {
      await montar(tester, comBusca: false);
      expect(find.byKey(const ValueKey('buscar-cnpj')), findsNothing);
    });

    testWidgets('a busca preenche só os vazios e mostra o cartão', (
      tester,
    ) async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta()));
      await montar(tester);
      await tester.enterText(campo('CNPJ (opcional)'), '00.000.000/0001-91');
      await tester.enterText(campo('Nome fantasia'), 'Meu nome');
      await tester.pump();

      await tester.tap(find.byKey(const ValueKey('buscar-cnpj')));
      await tester.pumpAndSettle();

      // Nome fantasia já digitado diverge: a pergunta aparece; mantém.
      expect(find.byKey(const ValueKey('divergencias-cnpj')), findsOneWidget);
      await tester.tap(find.text('Manter os atuais'));
      await tester.pumpAndSettle();

      expect(find.text('Meu nome'), findsOneWidget);
      expect(find.text('EMPRESA PUBLICA SA'), findsOneWidget);
      expect(find.text('70040912'), findsOneWidget);
      expect(find.text('6422-1/00 — Bancos múltiplos'), findsOneWidget);
      expect(find.byKey(const ValueKey('cartao-cnpj')), findsOneWidget);
      expect(find.textContaining('Fonte: BrasilAPI'), findsOneWidget);
      expect(find.byKey(const ValueKey('incluir-bloco-cnpj')), findsOneWidget);
    });

    testWidgets('divergência marcada é substituída', (tester) async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta()));
      await montar(tester);
      await tester.enterText(campo('CNPJ (opcional)'), '00000000000191');
      await tester.enterText(campo('Nome fantasia'), 'Meu nome');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('buscar-cnpj')));
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const ValueKey('substituir-nome_fantasia')));
      await tester.pump();
      await tester.tap(find.text('Substituir marcados'));
      await tester.pumpAndSettle();

      expect(find.text('Meu nome'), findsNothing);
      expect(find.text('EMPRESA'), findsOneWidget);
    });

    testWidgets('bloco marcado entra nas observações e anexa o cartão', (
      tester,
    ) async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta()));
      await montar(tester);
      await tester.enterText(campo('CNPJ (opcional)'), '00000000000191');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('buscar-cnpj')));
      await tester.pumpAndSettle();

      await tester.tap(find.text('Cadastrar'));
      await tester.pumpAndSettle();

      final pedido =
          verify(() => client.createMyCliente(captureAny())).captured.single
              as proto.CreateMyClienteRequest;
      expect(pedido.anexarCartaoCnpj, isTrue);
      expect(pedido.dados.observacoes, contains('via BrasilAPI'));
      expect(pedido.dados.razaoSocial, 'EMPRESA PUBLICA SA');
    });

    testWidgets('bloco desmarcado não é gravado', (tester) async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta()));
      await montar(tester);
      await tester.enterText(campo('CNPJ (opcional)'), '00000000000191');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('buscar-cnpj')));
      await tester.pumpAndSettle();

      await tester.ensureVisible(
        find.byKey(const ValueKey('incluir-bloco-cnpj')),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('incluir-bloco-cnpj')));
      await tester.pump();
      await tester.tap(find.text('Cadastrar'));
      await tester.pumpAndSettle();

      final pedido =
          verify(() => client.createMyCliente(captureAny())).captured.single
              as proto.CreateMyClienteRequest;
      expect(pedido.dados.observacoes, isNot(contains('BrasilAPI')));
      expect(pedido.anexarCartaoCnpj, isTrue, reason: 'o cartão é separado');
    });

    testWidgets('situação não ativa avisa sem bloquear', (tester) async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta(situacao: 'BAIXADA')));
      await montar(tester);
      await tester.enterText(campo('CNPJ (opcional)'), '00000000000191');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('buscar-cnpj')));
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('aviso-situacao-cnpj')), findsOneWidget);
      await tester.tap(find.text('Cadastrar'));
      await tester.pumpAndSettle();
      verify(() => client.createMyCliente(any())).called(1);
    });

    testWidgets('fonte fora do ar mantém o formulário e o cadastro manual', (
      tester,
    ) async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => falhaGrpc(proto.GrpcError.unavailable('fora')));
      await montar(tester);
      await tester.enterText(campo('CNPJ (opcional)'), '00000000000191');
      await tester.enterText(campo('Nome fantasia'), 'Cadastro manual');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('buscar-cnpj')));
      await tester.pumpAndSettle();

      expect(find.textContaining('preencha manualmente'), findsOneWidget);
      expect(find.byKey(const ValueKey('cartao-cnpj')), findsNothing);
      await tester.tap(find.text('Cadastrar'));
      await tester.pumpAndSettle();

      final pedido =
          verify(() => client.createMyCliente(captureAny())).captured.single
              as proto.CreateMyClienteRequest;
      expect(pedido.dados.nomeFantasia, 'Cadastro manual');
      expect(pedido.anexarCartaoCnpj, isFalse);
    });

    testWidgets('"Completar pelo CNPJ" abre buscando e preserva o cargo', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1400, 2400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta()));
      when(
        () => client.updateMyCliente(any()),
      ).thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
      final c = controller();
      bool? salvou;
      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (ctx) => TextButton(
              onPressed: () async => salvou = await abrirEdicaoComBuscaDeCnpj(
                ctx,
                const Cliente(
                  id: 9,
                  ativo: true,
                  contatos: 0,
                  dados: DadosCliente(
                    nomeFantasia: 'EMPRESA',
                    tipo: 'pj',
                    cnpj: '11222333000181',
                    cargoResponsavel: 'Gerente',
                  ),
                ),
                c,
              ),
              child: const Text('abrir'),
            ),
          ),
        ),
      );
      await tester.tap(find.text('abrir'));
      await tester.pumpAndSettle();
      verify(() => client.consultarCnpj(any())).called(1);

      await tester.tap(find.text('Salvar'));
      await tester.pumpAndSettle();

      final enviado =
          verify(() => client.updateMyCliente(captureAny())).captured.single
              as proto.UpdateMyClienteRequest;
      expect(enviado.id, 9);
      expect(enviado.anexarCartaoCnpj, isTrue);
      expect(enviado.dados.cargoResponsavel, 'Gerente');
      expect(enviado.dados.razaoSocial, 'EMPRESA PUBLICA SA');
      expect(salvou, isTrue);
    });

    testWidgets('trocar o CNPJ depois da busca descarta o cartão', (
      tester,
    ) async {
      when(
        () => client.consultarCnpj(any()),
      ).thenAnswer((_) => respostaGrpc(resposta()));
      await montar(tester);
      await tester.enterText(campo('CNPJ (opcional)'), '00000000000191');
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('buscar-cnpj')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('cartao-cnpj')), findsOneWidget);

      await tester.enterText(campo('CNPJ (opcional)'), '00.000.000/E08G-12');
      await tester.pump();

      expect(find.byKey(const ValueKey('cartao-cnpj')), findsNothing);
      await tester.tap(find.text('Cadastrar'));
      await tester.pumpAndSettle();
      final pedido =
          verify(() => client.createMyCliente(captureAny())).captured.single
              as proto.CreateMyClienteRequest;
      expect(pedido.anexarCartaoCnpj, isFalse);
    });
  });
}
