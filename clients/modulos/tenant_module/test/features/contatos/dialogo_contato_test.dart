import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:mocktail/mocktail.dart';
import 'package:tenant_module/src/features/contatos/data/datasources/contatos_datasources.dart';
import 'package:tenant_module/src/features/contatos/data/repositories/contatos_repositories.dart';
import 'package:tenant_module/src/features/contatos/domain/model/contato.dart';
import 'package:tenant_module/src/features/contatos/domain/services/cadastro_de_contato.dart';
import 'package:tenant_module/src/features/contatos/domain/services/juncao_de_contatos.dart';
import 'package:tenant_module/src/features/contatos/domain/usecases/contatos_usecases.dart';
import 'package:tenant_module/src/features/contatos/presentation/controllers/contatos_controllers.dart';
import 'package:tenant_module/src/features/contatos/presentation/widgets/dialogo_contato.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

/// C4 — cadastrar e corrigir cliente pela tela.
void main() {
  late _MockAdminClient client;

  setUpAll(() {
    registerFallbackValue(proto.CreateMyContatoRequest());
    registerFallbackValue(proto.PreverUniaoDeContatosRequest());
    registerFallbackValue(proto.JuntarContatosRequest());
    registerFallbackValue(proto.UpdateMyContatoRequest());
    registerFallbackValue(proto.DefinirMyContatoAtivoRequest());
    registerFallbackValue(proto.ListMyContatosRequest());
    registerFallbackValue(proto.AdicionarEmailDoContatoRequest());
    registerFallbackValue(proto.AtualizarEmailDoContatoRequest());
    registerFallbackValue(proto.RemoverEmailDoContatoRequest());
    registerFallbackValue(proto.AdicionarNumeroDoContatoRequest());
    registerFallbackValue(proto.AtualizarNumeroDoContatoRequest());
    registerFallbackValue(proto.RemoverNumeroDoContatoRequest());
    registerFallbackValue(proto.DefinirEmpresaPrincipalRequest());
    registerFallbackValue(proto.VincularMyContatoClienteRequest());
    registerFallbackValue(proto.ListarClientesDoContatoRequest());
  });

  setUp(() {
    client = _MockAdminClient();
    when(() => client.listMyContatos(any())).thenAnswer(
      (_) => respostaGrpc(proto.ListMyContatosResponse(contatos: [])),
    );
  });

  Contato contato({
    int id = 1,
    String nome = 'Maria',
    String telefone = '5511999998888',
    String email = '',
    String perfil = '',
    String cargo = '',
    String observacoes = '',
    List<EmailDeContato> emails = const [],
    List<NumeroDeContato> numeros = const [],
    List<EmpresaDeContato> empresas = const [],
  }) => Contato(
    id: id,
    telefone: telefone,
    nomeContato: nome,
    nomePerfilWhatsapp: perfil,
    email: email,
    ativo: true,
    ultimaInteracao: DateTime.now(),
    cadastradoEm: DateTime.now(),
    cargo: cargo,
    observacoes: observacoes,
    emails: emails,
    numeros: numeros,
    empresas: empresas,
  );

  CadastroDeContato cadastro() => CadastroDeContato(
    listar: ListarContatosUsecase(
      repository: ListarContatosRepository(
        datasource: ListarContatosDatasource(client: client),
      ),
    ),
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
  );

  ContatosController controlador() => ContatosController(
    listar: ListarContatosUsecase(
      repository: ListarContatosRepository(
        datasource: ListarContatosDatasource(client: client),
      ),
    ),
    definirAtivo: DefinirContatoAtivoUsecase(
      repository: DefinirContatoAtivoRepository(
        datasource: DefinirContatoAtivoDatasource(client: client),
      ),
    ),
    definirIa: DefinirIaDoContatoUsecase(
      repository: DefinirIaDoContatoRepository(
        datasource: DefinirIaDoContatoDatasource(client: client),
      ),
    ),
    iaEmLote: DefinirIaEmLoteUsecase(
      repository: DefinirIaEmLoteRepository(
        datasource: DefinirIaEmLoteDatasource(client: client),
      ),
    ),
    definirListaBranca: DefinirListaBrancaUsecase(
      repository: DefinirListaBrancaRepository(
        datasource: DefinirListaBrancaDatasource(client: client),
      ),
    ),
    importarArquivo: ImportarArquivoUsecase(
      repository: ImportarArquivoRepository(
        datasource: ImportarArquivoDatasource(client: client),
      ),
    ),
    listarImportacoes: ListarImportacoesUsecase(
      repository: ListarImportacoesRepository(
        datasource: ListarImportacoesDatasource(client: client),
      ),
    ),
    desfazerImportacao: DesfazerImportacaoUsecase(
      repository: DesfazerImportacaoRepository(
        datasource: DesfazerImportacaoDatasource(client: client),
      ),
    ),
  );

  Finder campo(String chave) => find.byKey(ValueKey('campo-$chave'));

  /// Abre a janela; o retorno diz se algo foi gravado, depois de fechada.
  Future<bool? Function()> montar(
    WidgetTester tester, {
    Contato? editando,
    bool somenteLeitura = false,
  }) async {
    tester.view.physicalSize = const Size(900, 1600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);

    bool? mudou;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Builder(
            builder: (context) => ElevatedButton(
              onPressed: () async => mudou = editando == null
                  ? await abrirCadastroDeContato(context, cadastro())
                  : await abrirEdicaoDeContato(
                      context,
                      editando,
                      cadastro(),
                      somenteLeitura: somenteLeitura,
                    ),
              child: const Text('abrir'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('abrir'));
    await tester.pumpAndSettle();
    return () => mudou;
  }

  void respondeCriacao({String telefone = '5511999998888'}) {
    when(() => client.createMyContato(any())).thenAnswer(
      (_) => respostaGrpc(
        proto.MyContatoResponse(
          contato: proto.MyContato(id: 9, telefone: telefone),
        ),
      ),
    );
  }

  testWidgets('cadastra mandando o telefone como foi digitado', (tester) async {
    // O cliente não normaliza: dois lugares decidindo o formato acabariam
    // discordando, e o servidor é quem grava.
    respondeCriacao();
    await montar(tester);

    await tester.enterText(campo('telefone'), '(11) 99999-8888');
    await tester.enterText(campo('nome'), 'Maria Silva');
    await tester.enterText(campo('email'), 'maria@exemplo.com');
    await tester.enterText(campo('cargo'), 'Compras');
    await tester.enterText(campo('setor'), 'Financeiro');
    await tester.enterText(campo('observacoes'), 'Prefere e-mail');
    await tester.tap(find.text('Cadastrar'));
    await tester.pumpAndSettle();

    final enviado =
        verify(() => client.createMyContato(captureAny())).captured.single
            as proto.CreateMyContatoRequest;
    expect(enviado.telefone, '(11) 99999-8888');
    expect(enviado.nomeContato, 'Maria Silva');
    expect(enviado.email, 'maria@exemplo.com');
    expect(enviado.cargo, 'Compras');
    expect(enviado.setor, 'Financeiro');
    expect(enviado.observacoes, 'Prefere e-mail');
  });

  testWidgets('telefone em branco nem chega ao servidor', (tester) async {
    await montar(tester);

    await tester.enterText(campo('nome'), 'Maria');
    await tester.tap(find.text('Cadastrar'));
    await tester.pumpAndSettle();

    expect(find.textContaining('Informe o telefone'), findsOneWidget);
    verifyNever(() => client.createMyContato(any()));
  });

  testWidgets('telefone repetido: a recusa fica dentro da janela', (
    tester,
  ) async {
    // Fechar e piscar um aviso atrás faria a pessoa perder o que digitou.
    when(() => client.createMyContato(any())).thenAnswer(
      (_) => falhaGrpc(
        proto.GrpcError.alreadyExists('já existe um contato com este telefone'),
      ),
    );
    await montar(tester);

    await tester.enterText(campo('telefone'), '11999998888');
    await tester.tap(find.text('Cadastrar'));
    await tester.pumpAndSettle();

    expect(find.byType(AlertDialog), findsOneWidget);
    expect(find.textContaining('já existe'), findsOneWidget);
  });

  testWidgets('editar só o nome não manda telefone nenhum', (tester) async {
    // Reenviar o número atual faria a recusa por histórico aparecer em toda
    // edição de nome.
    when(() => client.updateMyContato(any()))
        .thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
    await montar(tester, editando: contato());

    await tester.enterText(campo('nome'), 'Maria Souza');
    await tester.tap(find.text('Salvar'));
    await tester.pumpAndSettle();

    final enviado =
        verify(() => client.updateMyContato(captureAny())).captured.single
            as proto.UpdateMyContatoRequest;
    expect(enviado.telefone, isEmpty);
    expect(enviado.nomeContato, 'Maria Souza');
    // Só o que mudou viaja: o resto fica como está no servidor.
    expect(enviado.hasCargo(), isFalse);
    expect(enviado.hasObservacoes(), isFalse);
    expect(enviado.hasEmail(), isFalse);
  });

  testWidgets('apagar a observação manda o campo em branco', (tester) async {
    when(() => client.updateMyContato(any()))
        .thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
    final mudou = await montar(
      tester,
      editando: contato(cargo: 'Compras', observacoes: 'Prefere e-mail'),
    );

    await tester.enterText(campo('observacoes'), '');
    await tester.tap(find.text('Salvar'));
    await tester.pumpAndSettle();

    final enviado =
        verify(() => client.updateMyContato(captureAny())).captured.single
            as proto.UpdateMyContatoRequest;
    expect(enviado.hasObservacoes(), isTrue);
    expect(enviado.observacoes, isEmpty);
    expect(enviado.hasNomeContato(), isFalse);
    expect(mudou(), isTrue);
  });

  testWidgets('salvar sem mudar nada não chama o servidor', (tester) async {
    final mudou = await montar(tester, editando: contato(cargo: 'Compras'));

    await tester.tap(find.text('Salvar'));
    await tester.pumpAndSettle();

    verifyNever(() => client.updateMyContato(any()));
    expect(mudou(), isFalse);
  });

  testWidgets('avisa para não registrar dado sensível', (tester) async {
    await montar(tester, editando: contato());

    expect(find.textContaining('saúde, religião'), findsOneWidget);
  });

  testWidgets('só leitura mostra tudo e não oferece mudança', (tester) async {
    await montar(
      tester,
      editando: contato(
        cargo: 'Compras',
        observacoes: 'Prefere e-mail',
        emails: const [
          EmailDeContato(id: 1, email: 'a@exemplo.com', principal: true),
        ],
      ),
      somenteLeitura: true,
    );

    expect(find.text('Compras'), findsOneWidget);
    expect(find.text('Prefere e-mail'), findsOneWidget);
    expect(find.text('a@exemplo.com'), findsOneWidget);
    expect(find.text('Salvar'), findsNothing);
    expect(find.byKey(const ValueKey('adicionar-email')), findsNothing);
    expect(find.byKey(const ValueKey('menu-email-1')), findsNothing);
    expect(tester.widget<TextField>(campo('nome')).readOnly, isTrue);
  });

  group('empresas (plano 47, F2)', () {
    const duas = [
      EmpresaDeContato(clienteId: 5, nome: 'Gráfica Exemplo', principal: true),
      EmpresaDeContato(clienteId: 6, nome: 'Papelaria Lua'),
    ];
    proto.EmpresasDoContatoResponse lista(List<(int, String)> itens) =>
        proto.EmpresasDoContatoResponse(
          empresas: [
            for (final (id, nome) in itens)
              proto.EmpresaDoContato(clienteId: id, nome: nome),
          ],
        );

    testWidgets('tornar principal troca a ordem e avisa quem abriu', (
      tester,
    ) async {
      when(() => client.definirEmpresaPrincipal(any())).thenAnswer(
        (_) =>
            respostaGrpc(lista([(6, 'Papelaria Lua'), (5, 'Gráfica Exemplo')])),
      );
      final mudou = await montar(tester, editando: contato(empresas: duas));

      await tester.tap(find.byKey(const ValueKey('menu-empresa-6')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Tornar principal'));
      await tester.pumpAndSettle();

      final enviado =
          verify(() => client.definirEmpresaPrincipal(captureAny()))
                  .captured
                  .single
              as proto.DefinirEmpresaPrincipalRequest;
      expect(enviado.clienteId, 6);
      // Sem marca na resposta, a primeira da lista é a principal.
      expect(
        find.descendant(
          of: find.byKey(const ValueKey('empresa-6')),
          matching: find.text('principal'),
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancelar'));
      await tester.pumpAndSettle();
      expect(mudou(), isTrue);
    });

    testWidgets('desvincular manda vincular = false e relê a lista', (
      tester,
    ) async {
      when(
        () => client.vincularMyContatoCliente(any()),
      ).thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
      when(() => client.listarClientesDoContato(any()))
          .thenAnswer((_) => respostaGrpc(lista([(6, 'Papelaria Lua')])));
      await montar(tester, editando: contato(empresas: duas));

      await tester.tap(find.byKey(const ValueKey('menu-empresa-5')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Desvincular'));
      await tester.pumpAndSettle();

      final enviado =
          verify(() => client.vincularMyContatoCliente(captureAny()))
                  .captured
                  .single
              as proto.VincularMyContatoClienteRequest;
      expect(enviado.clienteId, 5);
      expect(enviado.vincular, isFalse);
      expect(find.byKey(const ValueKey('empresa-5')), findsNothing);
      expect(find.byKey(const ValueKey('empresa-6')), findsOneWidget);
    });

    testWidgets('só leitura não oferece mudança', (tester) async {
      await montar(
        tester,
        editando: contato(empresas: duas),
        somenteLeitura: true,
      );
      expect(find.text('Gráfica Exemplo'), findsOneWidget);
      expect(find.byKey(const ValueKey('vincular-empresa')), findsNothing);
      expect(find.byKey(const ValueKey('menu-empresa-5')), findsNothing);
    });
  });

  group('e-mails', () {
    const dois = [
      EmailDeContato(id: 1, email: 'a@exemplo.com', principal: true),
      EmailDeContato(id: 2, email: 'b@exemplo.com', rotulo: 'pessoal'),
    ];

    proto.EmailsDoContatoResponse lista(List<(int, String, bool)> itens) =>
        proto.EmailsDoContatoResponse(
          emails: [
            for (final (id, email, principal) in itens)
              proto.EmailDoContato(
                id: id,
                email: email,
                rotulo: 'trabalho',
                principal: principal,
              ),
          ],
        );

    testWidgets('adicionar grava na hora e mostra a lista do servidor', (
      tester,
    ) async {
      when(
        () => client.adicionarEmailDoContato(any()),
      ).thenAnswer((_) => respostaGrpc(lista([(7, 'novo@exemplo.com', true)])));
      final mudou = await montar(tester, editando: contato());

      await tester.tap(find.byKey(const ValueKey('adicionar-email')));
      await tester.pumpAndSettle();
      await tester.enterText(campo('endereco-de-email'), 'novo@exemplo.com');
      await tester.tap(find.byKey(const ValueKey('confirmar-email')));
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('email-7')), findsOneWidget);
      // Cancelar a janela não desfaz o e-mail já gravado.
      await tester.tap(find.text('Cancelar'));
      await tester.pumpAndSettle();
      expect(mudou(), isTrue);
    });

    testWidgets('tornar principal manda só isso', (tester) async {
      when(() => client.atualizarEmailDoContato(any())).thenAnswer(
        (_) => respostaGrpc(
          lista([(2, 'b@exemplo.com', true), (1, 'a@exemplo.com', false)]),
        ),
      );
      await montar(tester, editando: contato(emails: dois));

      await tester.tap(find.byKey(const ValueKey('menu-email-2')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Tornar principal'));
      await tester.pumpAndSettle();

      final enviado =
          verify(() => client.atualizarEmailDoContato(captureAny()))
                  .captured
                  .single
              as proto.AtualizarEmailDoContatoRequest;
      expect(enviado.emailId, 2);
      expect(enviado.principal, isTrue);
      expect(enviado.hasEmail(), isFalse);
      expect(enviado.hasRotulo(), isFalse);
    });

    testWidgets('recusa aparece na janela e a lista não muda', (tester) async {
      when(() => client.removerEmailDoContato(any())).thenAnswer(
        (_) => falhaGrpc(proto.GrpcError.invalidArgument('não deu')),
      );
      await montar(tester, editando: contato(emails: dois));

      await tester.tap(find.byKey(const ValueKey('menu-email-1')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Remover'));
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('erro-do-contato')), findsOneWidget);
      expect(find.byKey(const ValueKey('email-1')), findsOneWidget);
    });
  });

  group('números', () {
    const dois = [
      NumeroDeContato(id: 1, telefone: '5511988880001', principal: true),
      NumeroDeContato(id: 2, telefone: '5511977770002', rotulo: 'trabalho'),
    ];

    proto.NumerosDoContatoResponse lista(List<(int, String, bool)> itens) =>
        proto.NumerosDoContatoResponse(
          numeros: [
            for (final (id, telefone, principal) in itens)
              proto.NumeroDoContato(
                id: id,
                telefone: telefone,
                rotulo: 'celular',
                principal: principal,
                tipo: 'telefone',
              ),
          ],
        );

    testWidgets('adicionar grava na hora e mostra a lista do servidor', (
      tester,
    ) async {
      when(() => client.adicionarNumeroDoContato(any())).thenAnswer(
        (_) => respostaGrpc(
          lista([(1, '5511988880001', true), (9, '5511966660003', false)]),
        ),
      );
      final mudou = await montar(tester, editando: contato(numeros: dois));
      expect(campo('telefone'), findsNothing);

      await tester.tap(find.byKey(const ValueKey('adicionar-numero')));
      await tester.pumpAndSettle();
      await tester.enterText(campo('novo-numero'), '11 96666-0003');
      await tester.tap(find.byKey(const ValueKey('confirmar-numero')));
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('numero-9')), findsOneWidget);
      expect(mudou(), isNull, reason: 'a janela continua aberta');
      await tester.tap(find.text('Cancelar'));
      await tester.pumpAndSettle();
      expect(mudou(), isTrue);
    });

    testWidgets('número de outro contato diz de quem é', (tester) async {
      when(() => client.adicionarNumeroDoContato(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.NumerosDoContatoResponse(
            outroContatoId: 9,
            outroContatoNome: 'Beto Exemplo',
          ),
        ),
      );
      await montar(tester, editando: contato(numeros: dois));

      await tester.tap(find.byKey(const ValueKey('adicionar-numero')));
      await tester.pumpAndSettle();
      await tester.enterText(campo('novo-numero'), '11 96666-0003');
      await tester.tap(find.byKey(const ValueKey('confirmar-numero')));
      await tester.pumpAndSettle();

      expect(find.textContaining('Beto Exemplo'), findsOneWidget);
      expect(find.byKey(const ValueKey('numero-2')), findsOneWidget);
    });

    testWidgets('F5: número de outro contato oferece juntar os dois', (
      tester,
    ) async {
      GetIt.instance.registerSingleton<JuncaoDeContatos>(
        JuncaoDeContatos(
          prever: PreverUniaoUsecase(
            repository: PreverUniaoRepository(
              datasource: PreverUniaoDatasource(client: client),
            ),
          ),
          juntar: JuntarContatosUsecase(
            repository: JuntarContatosRepository(
              datasource: JuntarContatosDatasource(client: client),
            ),
          ),
          listar: ListarUnioesUsecase(
            repository: ListarUnioesRepository(
              datasource: ListarUnioesDatasource(client: client),
            ),
          ),
          desfazer: DesfazerUniaoUsecase(
            repository: DesfazerUniaoRepository(
              datasource: DesfazerUniaoDatasource(client: client),
            ),
          ),
        ),
      );
      addTearDown(GetIt.instance.reset);
      when(() => client.adicionarNumeroDoContato(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.NumerosDoContatoResponse(
            outroContatoId: 9,
            outroContatoNome: 'Beto Exemplo',
          ),
        ),
      );
      when(() => client.preverUniaoDeContatos(any())).thenAnswer(
        (_) => respostaGrpc(proto.PreverUniaoDeContatosResponse(resumo: 'r')),
      );
      when(() => client.juntarContatos(any())).thenAnswer(
        (_) => respostaGrpc(proto.JuntarContatosResponse(uniaoId: 5)),
      );
      final mudou = await montar(tester, editando: contato(numeros: dois));

      await tester.tap(find.byKey(const ValueKey('adicionar-numero')));
      await tester.pumpAndSettle();
      await tester.enterText(campo('novo-numero'), '11 96666-0003');
      await tester.tap(find.byKey(const ValueKey('confirmar-numero')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('juntar-com-o-dono')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirmar-juncao')));
      await tester.pumpAndSettle();

      final pedido =
          verify(
                () => client.preverUniaoDeContatos(captureAny()),
              ).captured.first
              as proto.PreverUniaoDeContatosRequest;
      expect((pedido.principalId, pedido.unidoId), (1, 9));
      // O cadastro aberto ficou velho: a janela fecha e a lista recarrega.
      expect(mudou(), isTrue);
    });

    testWidgets('tornar principal manda só isso', (tester) async {
      when(() => client.atualizarNumeroDoContato(any())).thenAnswer(
        (_) => respostaGrpc(
          lista([(2, '5511977770002', true), (1, '5511988880001', false)]),
        ),
      );
      await montar(tester, editando: contato(numeros: dois));

      await tester.tap(find.byKey(const ValueKey('menu-numero-2')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Tornar principal'));
      await tester.pumpAndSettle();

      final enviado =
          verify(() => client.atualizarNumeroDoContato(captureAny()))
                  .captured
                  .single
              as proto.AtualizarNumeroDoContatoRequest;
      expect(enviado.numeroId, 2);
      expect(enviado.principal, isTrue);
      expect(enviado.hasRotulo(), isFalse);
    });

    testWidgets('número não reconhecido pede o número certo', (tester) async {
      when(() => client.adicionarNumeroDoContato(any()))
          .thenAnswer((_) => respostaGrpc(lista([(5, '5511955550004', true)])));
      await montar(
        tester,
        editando: contato(
          telefone: '82506422431828',
          numeros: const [
            NumeroDeContato(
              id: 4,
              telefone: '82506422431828',
              principal: true,
              tipo: 'lid',
            ),
          ],
        ),
      );
      expect(find.text('Número não reconhecido'), findsOneWidget);

      await tester.tap(find.text('Informar o número'));
      await tester.pumpAndSettle();
      await tester.enterText(campo('novo-numero'), '11 95555-0004');
      await tester.tap(find.byKey(const ValueKey('confirmar-numero')));
      await tester.pumpAndSettle();

      final enviado =
          verify(() => client.adicionarNumeroDoContato(captureAny()))
                  .captured
                  .single
              as proto.AdicionarNumeroDoContatoRequest;
      expect(enviado.principal, isTrue);
    });
  });

  testWidgets('mudar o número manda o número novo', (tester) async {
    when(() => client.updateMyContato(any()))
        .thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
    await montar(tester, editando: contato());

    await tester.enterText(campo('telefone'), '11888887777');
    await tester.tap(find.text('Salvar'));
    await tester.pumpAndSettle();

    final enviado =
        verify(() => client.updateMyContato(captureAny())).captured.single
            as proto.UpdateMyContatoRequest;
    expect(enviado.telefone, '11888887777');
  });

  testWidgets('a edição avisa que o número trava depois da primeira conversa', (
    tester,
  ) async {
    await montar(tester, editando: contato());

    expect(find.textContaining('não tiver conversa'), findsOneWidget);
  });

  testWidgets('o cadastro explica o DDI que se assume', (tester) async {
    await montar(tester);

    expect(find.textContaining('Brasil (55)'), findsOneWidget);
  });

  testWidgets('o nome do perfil do WhatsApp aparece na edição', (tester) async {
    // É muitas vezes o único nome que se tem da pessoa, e ajuda a confirmar
    // que se está editando quem se pensa.
    await montar(
      tester,
      editando: contato(nome: '', perfil: 'Mari 💜'),
    );

    expect(find.textContaining('Mari 💜'), findsOneWidget);
  });

  testWidgets('cancelar não escreve nada', (tester) async {
    await montar(tester);

    await tester.tap(find.text('Cancelar'));
    await tester.pumpAndSettle();

    verifyNever(() => client.createMyContato(any()));
    expect(find.byType(AlertDialog), findsNothing);
  });

  group('tirar da lista', () {
    Future<ContatosController> montarLinha(WidgetTester tester) async {
      final controller = controlador();
      addTearDown(controller.close);
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Builder(
              builder: (context) => ElevatedButton(
                onPressed: () =>
                    abrirDesativacaoDeContato(context, contato(), controller),
                child: const Text('abrir'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('abrir'));
      await tester.pumpAndSettle();
      return controller;
    }

    testWidgets('pede confirmação e diz o que acontece com o histórico', (
      tester,
    ) async {
      await montarLinha(tester);

      expect(find.textContaining('continuam guardadas'), findsOneWidget);

      await tester.tap(find.text('Cancelar'));
      await tester.pumpAndSettle();
      verifyNever(() => client.definirMyContatoAtivo(any()));
    });

    testWidgets('confirmando, desativa', (tester) async {
      when(
        () => client.definirMyContatoAtivo(any()),
      ).thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));
      await montarLinha(tester);

      await tester.tap(find.text('Tirar da lista'));
      await tester.pumpAndSettle();

      final enviado =
          verify(() => client.definirMyContatoAtivo(captureAny()))
                  .captured
                  .single
              as proto.DefinirMyContatoAtivoRequest;
      expect(enviado.id, 1);
      expect(enviado.ativo, isFalse);
    });
  });
}
