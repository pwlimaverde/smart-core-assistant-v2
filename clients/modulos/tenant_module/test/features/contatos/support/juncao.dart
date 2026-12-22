import 'package:api_client/api_client.dart' as proto;
import 'package:tenant_module/src/features/contatos/data/datasources/contatos_datasources.dart';
import 'package:tenant_module/src/features/contatos/data/repositories/contatos_repositories.dart';
import 'package:tenant_module/src/features/contatos/domain/services/juncao_de_contatos.dart';
import 'package:tenant_module/src/features/contatos/domain/usecases/contatos_usecases.dart';

/// F5 (plano 47) — a junção montada sobre um cliente gRPC de mentira.
JuncaoDeContatos juncaoCom(proto.AdminServiceClient client) => JuncaoDeContatos(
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
  sugerir: ListarSugestoesUsecase(
    repository: ListarSugestoesRepository(
      datasource: ListarSugestoesDatasource(client: client),
    ),
  ),
  marcarDistintos: MarcarDistintosUsecase(
    repository: MarcarDistintosRepository(
      datasource: MarcarDistintosDatasource(client: client),
    ),
  ),
);
