import 'dart:async';

import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:mocktail/mocktail.dart';
import 'package:tenant_module/src/features/clientes/data/datasources/clientes_datasources.dart';
import 'package:tenant_module/src/features/clientes/data/repositories/clientes_repositories.dart';
import 'package:tenant_module/src/features/clientes/domain/usecases/clientes_usecases.dart';
import 'package:tenant_module/src/features/contatos/data/datasources/contatos_datasources.dart';
import 'package:tenant_module/src/features/contatos/data/repositories/contatos_repositories.dart';
import 'package:tenant_module/src/features/contatos/domain/services/cadastro_de_contato.dart';
import 'package:tenant_module/src/features/contatos/domain/usecases/contatos_usecases.dart';
import 'package:tenant_module/src/shared/vincular_contato_a_cliente.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

/// F2 (plano 47) — o seletor de cliente das três portas do vínculo.
void main() {
  late _MockAdminClient client;
  final getIt = GetIt.instance;

  proto.ListMyClientesResponse clientes(List<(int, String)> itens) =>
      proto.ListMyClientesResponse(
        clientes: [
          for (final (id, nome) in itens)
            proto.MyCliente(
              id: id,
              ativo: true,
              dados: proto.DadosMyCliente(nomeFantasia: nome),
            ),
        ],
      );

  setUpAll(() {
    registerFallbackValue(proto.ListMyClientesRequest());
    registerFallbackValue(proto.CreateMyClienteRequest());
    registerFallbackValue(proto.VincularMyContatoClienteRequest());
    registerFallbackValue(proto.ListarClientesDoContatoRequest());
  });

  setUp(() {
    client = _MockAdminClient();
    when(() => client.listMyClientes(any()))
        .thenAnswer((_) => respostaGrpc(clientes([(9, 'Padaria Sol')])));
    when(() => client.vincularMyContatoCliente(any()))
        .thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
    when(() => client.listarClientesDoContato(any()))
        .thenAnswer((_) => respostaGrpc(proto.EmpresasDoContatoResponse()));

    final listar = ListarContatosUsecase(
      repository: ListarContatosRepository(
        datasource: ListarContatosDatasource(client: client),
      ),
    );
    getIt
      ..registerSingleton(
        ListarClientesUsecase(
          repository: ListarClientesRepository(
            datasource: ListarClientesDatasource(client: client),
          ),
        ),
      )
      ..registerSingleton(
        SalvarClienteUsecase(
          repository: SalvarClienteRepository(
            datasource: SalvarClienteDatasource(client: client),
          ),
        ),
      )
      ..registerSingleton(
        DefinirClienteAtivoUsecase(
          repository: DefinirClienteAtivoRepository(
            datasource: DefinirClienteAtivoDatasource(client: client),
          ),
        ),
      )
      ..registerSingleton(
        ListarContatosDoClienteUsecase(
          repository: ListarContatosDoClienteRepository(
            datasource: ListarContatosDoClienteDatasource(client: client),
          ),
        ),
      )
      ..registerSingleton(
        VincularContatoUsecase(
          repository: VincularContatoRepository(
            datasource: VincularContatoDatasource(client: client),
          ),
        ),
      )
      ..registerSingleton(
        ConsultarCnpjUsecase(
          repository: ConsultarCnpjRepository(
            datasource: ConsultarCnpjDatasource(client: client),
          ),
        ),
      )
      ..registerSingleton(
        CadastroDeContato(
          listar: listar,
          criar: CriarContatoUsecase(
            repository: CriarContatoRepository(
              datasource: CriarContatoDatasource(client: client),
            ),
          ),
          atualizar: AtualizarContatoUsecase(
            repository: AtualizarContatoRepository(
              datasource: AtualizarContatoDatasource(client: client),
            ),
          ),
          salvarEmail: SalvarEmailUsecase(
            repository: SalvarEmailRepository(
              datasource: SalvarEmailDatasource(client: client),
            ),
          ),
          removerEmail: RemoverEmailUsecase(
            repository: RemoverEmailRepository(
              datasource: RemoverEmailDatasource(client: client),
            ),
          ),
          alterarNumero: AlterarNumeroUsecase(
            repository: AlterarNumeroRepository(
              datasource: AlterarNumeroDatasource(client: client),
            ),
          ),
          alterarEmpresa: AlterarEmpresaUsecase(
            repository: AlterarEmpresaRepository(
              datasource: AlterarEmpresaDatasource(client: client),
            ),
          ),
        ),
      );
  });
  tearDown(getIt.reset);

  Future<bool? Function()> abrir(WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 2400);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    bool? ligou;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Builder(
            builder: (context) => TextButton(
              onPressed: () async =>
                  ligou = await vincularContatoACliente(context, 4),
              child: const Text('abrir'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('abrir'));
    await tester.pumpAndSettle();
    return () => ligou;
  }

  final busca = find.byKey(const ValueKey('busca-de-cliente'));

  proto.VincularMyContatoClienteRequest vinculo() =>
      verify(() => client.vincularMyContatoCliente(captureAny()))
              .captured
              .single
          as proto.VincularMyContatoClienteRequest;

  testWidgets('buscar e tocar liga o contato ao cliente', (tester) async {
    final ligou = await abrir(tester);
    await tester.enterText(busca, 'padaria');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Padaria Sol'));
    await tester.pumpAndSettle();

    final enviado = vinculo();
    expect(enviado.contatoId, 4);
    expect(enviado.clienteId, 9);
    expect(enviado.vincular, isTrue);
    expect(ligou(), isTrue);
  });

  testWidgets('criar cadastra o cliente e já liga', (tester) async {
    when(() => client.createMyCliente(any())).thenAnswer(
      (_) => respostaGrpc(
        proto.MyClienteResponse(cliente: proto.MyCliente(id: 12)),
      ),
    );
    final ligou = await abrir(tester);
    await tester.tap(find.byKey(const ValueKey('criar-cliente')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'Nome fantasia'),
      'Gráfica Exemplo',
    );
    await tester.tap(find.text('Cadastrar'));
    await tester.pumpAndSettle();

    expect(vinculo().clienteId, 12);
    expect(ligou(), isTrue);
  });

  testWidgets('fechar não liga nada', (tester) async {
    final ligou = await abrir(tester);
    await tester.tap(find.text('Fechar'));
    await tester.pumpAndSettle();
    verifyNever(() => client.vincularMyContatoCliente(any()));
    expect(ligou(), isFalse);
  });

  testWidgets('recusa do servidor vira aviso', (tester) async {
    when(() => client.vincularMyContatoCliente(any()))
        .thenAnswer((_) => falhaGrpc(proto.GrpcError.permissionDenied('não')));
    final ligou = await abrir(tester);
    await tester.enterText(busca, 'padaria');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Padaria Sol'));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsOneWidget);
    expect(ligou(), isFalse);
  });

  testWidgets('busca antiga que responde depois não troca a lista', (
    tester,
  ) async {
    final lenta = Completer<proto.ListMyClientesResponse>();
    when(() => client.listMyClientes(any())).thenAnswer((i) {
      final termo =
          (i.positionalArguments.single as proto.ListMyClientesRequest).busca;
      return termo == 'pa'
          ? FakeResponseFuture(lenta.future)
          : respostaGrpc(clientes([(9, 'Padaria Sol')]));
    });
    await abrir(tester);

    await tester.enterText(busca, 'pa');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.enterText(busca, 'pad');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    expect(find.text('Padaria Sol'), findsOneWidget);

    lenta.complete(clientes([(3, 'Papelaria Lua')]));
    await tester.pumpAndSettle();
    expect(find.text('Padaria Sol'), findsOneWidget);
    expect(find.text('Papelaria Lua'), findsNothing);
  });
}
